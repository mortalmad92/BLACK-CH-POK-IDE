//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-QUEUE-PANEL; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Explicit local queue management in the existing IDE; no automatic dispatch.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_queue.rs.
#![forbid(unsafe_code)]
#[path="blackchpok_conversations.rs"]
mod blackchpok_conversations;
use crate::{blackchpok_autonomous_policy::BlackChpokTaskStatus,
    blackchpok_language::BlackChpokLanguage,
    blackchpok_agent::{BlackChpokLocalModel,BlackChpokModelError,BlackChpokResumeScope},
    blackchpok_agent_worker::{BlackChpokAgentWorker,BlackChpokWorkerStatus,BlackChpokWorkerCompiler},
    blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask,BlackChpokTicket,BlackChpokOperationId,BlackChpokOperationState,BlackChpokOperationReceipt,BlackChpokStagedReview,BlackChpokDisplayRow},
    blackchpok_verification::{BlackChpokWorkspaceTools,BlackChpokEditObservation,BlackChpokToolCode,BlackChpokPermissionMode}};
use crate::blackchpok_native_profile::BlackChpokV5SessionIdentity;
use eframe::egui;
use std::{collections::BTreeMap,fs,io,path::{Path,PathBuf},sync::mpsc::{self,Receiver}};

const BLACKCHPOK_PROFILE_DIR:&str="blackchpok_queue_profile";
fn blackchpok_profile_path(parent:&Path,create:bool)->io::Result<PathBuf>{
    if !parent.is_absolute(){return Err(io::ErrorKind::InvalidInput.into());}
    let before=fs::symlink_metadata(parent)?;
    if !before.is_dir()||before.file_type().is_symlink(){return Err(io::ErrorKind::PermissionDenied.into());}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes()&0x400!=0{return Err(io::ErrorKind::PermissionDenied.into());}
    }
    let parent=parent.canonicalize()?;
    if parent.parent().is_none(){return Err(io::ErrorKind::PermissionDenied.into());}
    let root=parent.join(BLACKCHPOK_PROFILE_DIR);
    // Recovery inspection must not create a profile or choose a new root.
    if create{
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)]{
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&root){
            Ok(())=>crate::blackchpok_durable::blackchpok_sync_directory(&parent)?,
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(),
            Err(e)=>return Err(e),
        }
    }
    let meta=fs::symlink_metadata(&root)?;
    if !meta.is_dir()||meta.file_type().is_symlink()||root.canonicalize()?!=root{
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]{
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode()&0o077!=0{return Err(io::ErrorKind::PermissionDenied.into());}
    }
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()&0x400!=0{return Err(io::ErrorKind::PermissionDenied.into());}
    }
    Ok(root)
}
fn blackchpok_open_profile(parent:&Path)->io::Result<BlackChpokNativeQueue>{
    BlackChpokNativeQueue::blackchpok_open_indexed(&blackchpok_profile_path(parent,true)?)
}
// Default setup is an explicit GUI action, never an automatic write on
// application startup. Derive only the existing app's local config
// hierarchy, not a model-provided directory or a workspace path.
pub(crate) fn blackchpok_default_profile_parent(path:&Path)->io::Result<PathBuf>{
    if !path.is_absolute()||path.file_name()!=Some(std::ffi::OsStr::new("RUST")){
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let product=path.parent().filter(|p|p.file_name()==Some(std::ffi::OsStr::new("BlackChpokIDE")))
        .ok_or(io::ErrorKind::InvalidInput)?;
    let base=product.parent().filter(|p|p.parent().is_some()).ok_or(io::ErrorKind::InvalidInput)?;
    // Allow the ordinary OS config base to be absent on a clean install,
    // but never recursively create an unbounded caller-supplied tree.
    let base=match fs::symlink_metadata(base){
        Ok(meta)=>{
            if !meta.is_dir()||crate::blackchpok_verification::blackchpok_linked(&meta){
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            base.canonicalize()?
        }
        Err(error) if error.kind()==io::ErrorKind::NotFound=>{
            let parent=base.parent().ok_or(io::ErrorKind::InvalidInput)?.canonicalize()?;
            if parent.parent().is_none(){return Err(io::ErrorKind::PermissionDenied.into());}
            let name=base.file_name().ok_or(io::ErrorKind::InvalidInput)?;
            blackchpok_config_child(&parent,name)?
        }
        Err(error)=>return Err(error),
    };
    let product=blackchpok_config_child(&base,std::ffi::OsStr::new("BlackChpokIDE"))?;
    blackchpok_config_child(&product,std::ffi::OsStr::new("RUST"))
}
pub(crate) fn blackchpok_config_child(parent:&Path,name:&std::ffi::OsStr)->io::Result<PathBuf>{
    // Only one normal component; reject links, aliases, and foreign
    // group/world-writable app directories before opening the queue.
    if !parent.is_absolute()||parent.canonicalize()?!=parent
        ||!matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(),[std::path::Component::Normal(_)]){
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let child=parent.join(name);
    let parent_scope=BlackChpokWorkspaceTools::blackchpok_new(parent)
        .map_err(|_|io::ErrorKind::PermissionDenied)?;
    let mut builder=fs::DirBuilder::new();
    #[cfg(unix)]{
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    parent_scope.blackchpok_verify_root().map_err(|_|io::ErrorKind::PermissionDenied)?;
    match builder.create(&child){
        Ok(())=>crate::blackchpok_durable::blackchpok_sync_directory(parent)?,
        Err(error) if error.kind()==io::ErrorKind::AlreadyExists=>(),
        Err(error)=>return Err(error),
    }
    let meta=fs::symlink_metadata(&child)?;
    if !meta.is_dir()||crate::blackchpok_verification::blackchpok_linked(&meta)||child.canonicalize()?!=child{
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]{
        use std::os::unix::fs::MetadataExt;
        if meta.mode()&0o022!=0{return Err(io::ErrorKind::PermissionDenied.into());}
    }
    parent_scope.blackchpok_verify_root().map_err(|_|io::ErrorKind::PermissionDenied)?;
    Ok(child)
}
fn blackchpok_open_default_profile(parent:&Path)->io::Result<BlackChpokNativeQueue>{
    blackchpok_open_profile(&blackchpok_default_profile_parent(parent)?)
}
fn blackchpok_inspect_profile_stage(parent:&Path)->io::Result<BlackChpokStagedReview>{
    BlackChpokNativeQueue::blackchpok_inspect_staged(&blackchpok_profile_path(parent,false)?)
}
fn blackchpok_confirm_profile_stage(review:BlackChpokStagedReview,confirmed:bool)->io::Result<BlackChpokNativeQueue>{
    if !confirmed{return Err(io::ErrorKind::PermissionDenied.into());}
    // Exact reviewed bytes are rechecked under the native writer lease.
    // Never promote a staged revision or grant task/effect authorization.
    BlackChpokNativeQueue::blackchpok_recover_reviewed_stage(review)
}
fn blackchpok_enqueue_goal(queue:&mut BlackChpokNativeQueue,root:&Path,chat:String,goal:String)->io::Result<()>{
    let tools=BlackChpokWorkspaceTools::blackchpok_new(root).map_err(|_|io::ErrorKind::PermissionDenied)?;
    blackchpok_enqueue_bound_goal(queue,&tools,chat,goal)
}
fn blackchpok_enqueue_bound_goal(queue:&mut BlackChpokNativeQueue,tools:&BlackChpokWorkspaceTools,chat:String,goal:String)->io::Result<()>{
    tools.blackchpok_verify_root().map_err(|_|io::ErrorKind::PermissionDenied)?;
    let workspace=tools.blackchpok_workspace();
    let profile=queue.blackchpok_evidence_root();
    if workspace.starts_with(profile)||profile.starts_with(workspace){return Err(io::ErrorKind::PermissionDenied.into());}
    let workspace=workspace.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    // A local monotonic identifier under the exclusive queue writer.
    // This is not a cryptographic authorization token.
    let mut number=queue.blackchpok_task_count().checked_add(1).ok_or(io::ErrorKind::InvalidInput)?;
    let id=loop{
        let id=format!("blackchpok_task_{number}");
        if !queue.blackchpok_task_exists(&id)?{break id;}
        number=number.checked_add(1).ok_or(io::ErrorKind::InvalidInput)?;
    };
    tools.blackchpok_verify_root().map_err(|_|io::ErrorKind::PermissionDenied)?;
    queue.blackchpok_enqueue(BlackChpokNewTask{id,chat_id:chat,workspace,goal,from_user:true,dependencies:vec![]})
}
fn blackchpok_enqueue_scoped_goal(queue:&mut BlackChpokNativeQueue,root:&Path,chat:String,goal:String,
    resume:Option<&BlackChpokResumeScope>)->io::Result<()>{
    if let Some(scope)=resume{
        scope.blackchpok_check_queue_scope(queue,root,&chat).map_err(|_|io::ErrorKind::PermissionDenied)?;
    }
    blackchpok_enqueue_goal(queue,root,chat,goal)
}
// Read-only host observation, never recovery/rollback authority. Bind
// the exact persisted ticket and SHA-256 receipt before opening a workspace.
pub(crate) fn blackchpok_inspect_task_edit(queue:&BlackChpokNativeQueue,ticket:&BlackChpokTicket,id:BlackChpokOperationId)
    ->Result<BlackChpokEditObservation,BlackChpokToolCode>{
    let receipt=queue.blackchpok_edit_receipt(ticket,id).map_err(|_|BlackChpokToolCode::Unavailable)?;
    if receipt.evidence_sha256.is_none(){return Err(BlackChpokToolCode::PermissionDenied);}
    let tools=BlackChpokWorkspaceTools::blackchpok_new_with_mode(Path::new(&ticket.workspace),BlackChpokPermissionMode::ReadOnly)?;
    tools.blackchpok_inspect_edit(queue,ticket,id)
}
struct BlackChpokQueueInspection{
    ticket:BlackChpokTicket,
    id:BlackChpokOperationId,
    observation:Result<BlackChpokEditObservation,BlackChpokToolCode>,
}
struct BlackChpokHistoryView{ticket:BlackChpokTicket,result:Option<String>,receipts:Option<Vec<BlackChpokOperationReceipt>>,dependencies:Option<Vec<String>>,goal:Option<String>}
#[derive(Clone,Copy)]
enum BlackChpokHistoryRequest{Result,Journal,Spec}
type BlackChpokQueueReply=(Option<BlackChpokNativeQueue>,io::Result<()>,Option<BlackChpokQueueInspection>,Option<BlackChpokStagedReview>,Option<BlackChpokHistoryView>,Option<Vec<BlackChpokDisplayRow>>);
const BLACKCHPOK_RECEIPTS_PER_PAGE:usize=32;
fn blackchpok_worker_status_key(status:BlackChpokWorkerStatus)->&'static str{
    match status{
        BlackChpokWorkerStatus::Accepted=>"blackchpok_queue_agent_accepted",
        BlackChpokWorkerStatus::Stopped=>"blackchpok_queue_agent_stopped",
        BlackChpokWorkerStatus::NoTask=>"blackchpok_queue_agent_no_task",
        BlackChpokWorkerStatus::ResourceReleased=>"blackchpok_queue_agent_resource_released",
    }
}
fn blackchpok_draft_allows_start(goal:&str,has_resume:bool)->bool{
    has_resume||goal.trim().is_empty()
}
// The caller retains its exact owned input until the worker exists.
// A failed launch or disconnected handoff cannot drop the queue lease.
fn blackchpok_spawn_io<I:Send+'static>(
    input:&mut Option<I>,ctx:&egui::Context,
    work:impl FnOnce(I)->BlackChpokQueueReply+Send+'static,
    spawn:impl FnOnce(Box<dyn FnOnce()+Send>)->io::Result<()>,
)->io::Result<Receiver<BlackChpokQueueReply>>{
    if input.is_none(){return Err(io::ErrorKind::NotFound.into());}
    let (input_tx,input_rx)=mpsc::sync_channel::<I>(1);
    let (tx,rx)=mpsc::sync_channel(1);
    let ctx=ctx.clone();
    spawn(Box::new(move||{
        if let Ok(input)=input_rx.recv(){
            let _=tx.send(work(input));ctx.request_repaint();
        }
    }))?;
    if let Err(error)=input_tx.send(input.take().expect("checked input slot")){
        *input=Some(error.0);
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    Ok(rx)
}
fn blackchpok_spawn_queue_io(job:Box<dyn FnOnce()+Send>)->io::Result<()>{
    std::thread::Builder::new().name("blackchpok_queue_io".into()).spawn(job).map(|_|())
}
// A one-shot host-prepared execution grant. The GUI may consume or
// discard it, but cannot construct one from a path, hash or Model Hub
// observation. No model/native session is loaded while waiting for Start.
struct BlackChpokPreparedAgent{
    workspace:PathBuf,
    chat:String,
    identity:BlackChpokV5SessionIdentity,
    guardian:bool,
    research:bool,
    tools:BlackChpokWorkspaceTools,
    start:Box<dyn FnOnce(&mut BlackChpokQueuePanel,BlackChpokWorkspaceTools)->io::Result<()>+Send>,
}
#[cfg(all(windows,target_arch="x86_64"))]
struct BlackChpokHostJob{
    stop:std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker:std::thread::JoinHandle<io::Result<crate::blackchpok_host_admission::BlackChpokPreparedHost>>,
}
#[derive(Default)]
pub(crate) struct BlackChpokQueuePanel{
    #[cfg(all(windows,target_arch="x86_64"))]
    host_profile:String,
    #[cfg(all(windows,target_arch="x86_64"))]
    host_restore:Option<crate::blackchpok_preferences::BlackChpokHostPreference>,
    #[cfg(all(windows,target_arch="x86_64"))]
    host_preference_candidate:Option<crate::blackchpok_preferences::BlackChpokHostPreference>,
    #[cfg(all(windows,target_arch="x86_64"))]
    host_job:Option<BlackChpokHostJob>,
    #[cfg(all(windows,target_arch="x86_64"))]
    host_error:Option<io::ErrorKind>,
    prepared_agent:Option<BlackChpokPreparedAgent>,
    default_parent:Option<PathBuf>,
    parent:String,workspace:String,chat:String,goal:String,
    workspace_scope:Option<std::sync::Arc<BlackChpokWorkspaceTools>>,
    pending_goal:Option<String>,
    goal_notice:Option<bool>,
    queue:Option<BlackChpokNativeQueue>,
    worker:Option<Receiver<BlackChpokQueueReply>>,
    agent_worker:Option<BlackChpokAgentWorker>,
    agent_status:Option<BlackChpokWorkerStatus>,
    agent_limit:Option<&'static str>,
    agent_resume:Option<BlackChpokResumeScope>,
    agent_goal:String,
    workbench_draft:String,
    workbench_submission:bool,
    conversations:blackchpok_conversations::BlackChpokConversations,
    agent_goal_notice:Option<bool>,
    inspection:Option<BlackChpokQueueInspection>,
    staged:Option<BlackChpokStagedReview>,
    stage_confirmed:bool,
    inspection_pages:BTreeMap<String,usize>,
    task_page:usize,
    history_id:String,
    history_exact:Option<String>,
    display_rows:Option<Vec<BlackChpokDisplayRow>>,
    history_view:Option<BlackChpokHistoryView>,
    error:bool,
}
impl BlackChpokQueuePanel{
    /// Trusted application host supplies an already exclusively opened
    /// queue. No profile provisioning or implicit admission.
    pub(crate) fn blackchpok_from_owned_queue(queue:BlackChpokNativeQueue)->Self{
        Self{queue:Some(queue),..Self::default()}
    }
    pub(crate) fn blackchpok_has_prepared_agent(&self)->bool{self.prepared_agent.is_some()}
    pub(crate) fn blackchpok_has_host_profile(&self)->bool{
        #[cfg(all(windows,target_arch="x86_64"))]{!self.host_profile.is_empty()}
        #[cfg(not(all(windows,target_arch="x86_64")))]{false}
    }
    fn blackchpok_bound_first_draft(&self)->bool{
        self.goal.trim().is_empty()||(self.goal.len()<=8192&&!self.chat.trim().is_empty()
            &&self.workspace_scope.as_ref().is_some_and(|scope|
                scope.blackchpok_workspace()==Path::new(&self.workspace)&&scope.blackchpok_verify_root().is_ok()))
    }
    fn blackchpok_host_busy(&self)->bool{
        #[cfg(all(windows,target_arch="x86_64"))]{self.host_job.is_some()}
        #[cfg(not(all(windows,target_arch="x86_64")))]{false}
    }
    #[cfg(all(windows,target_arch="x86_64"))]
    pub(crate) fn blackchpok_set_host_profile(&mut self,path:String){self.host_profile=path;self.host_restore=None;}
    #[cfg(all(windows,target_arch="x86_64"))]
    pub(crate) fn blackchpok_restore_host_preference(&mut self,preference:&crate::blackchpok_preferences::BlackChpokHostPreference){
        if self.host_profile.is_empty()&&self.prepared_agent.is_none()&&self.queue.is_none(){
            self.host_profile=preference.path.clone();
            self.host_restore=Some(preference.clone());
        }
    }
    #[cfg(all(windows,target_arch="x86_64"))]
    pub(crate) fn blackchpok_set_prepared_host_preference(&mut self,preference:Option<crate::blackchpok_preferences::BlackChpokHostPreference>){
        self.host_preference_candidate=preference;
    }
    #[cfg(all(windows,target_arch="x86_64"))]
    pub(crate) fn blackchpok_adopt_host_queue(&mut self,queue:Option<BlackChpokNativeQueue>,root:&Path)->io::Result<()>{
        match (self.queue.as_ref(),queue){
            (Some(current),None) if current.blackchpok_evidence_root()==root=>Ok(()),
            (None,Some(queue)) if queue.blackchpok_evidence_root()==root=>{self.queue=Some(queue);Ok(())}
            _=>Err(io::ErrorKind::PermissionDenied.into()),
        }
    }
    #[cfg(all(windows,target_arch="x86_64"))]
    fn blackchpok_start_host_preparation(&mut self,ctx:&egui::Context,
        expected:Option<crate::blackchpok_preferences::BlackChpokHostPreference>,selected_model:Option<PathBuf>){
        if self.blackchpok_host_busy()||self.worker.is_some()||self.agent_worker.is_some()||self.prepared_agent.is_some()
            ||self.staged.is_some()||self.pending_goal.is_some()||!self.blackchpok_bound_first_draft()
            ||!blackchpok_draft_allows_start(&self.agent_goal,self.agent_resume.is_some())
            ||(!self.goal.trim().is_empty()&&!self.agent_goal.trim().is_empty()){return;}
        let path=PathBuf::from(&self.host_profile);
        if !path.is_absolute(){self.host_error=Some(io::ErrorKind::InvalidInput);return;}
        let root=self.queue.as_ref().map(|q|q.blackchpok_evidence_root().to_path_buf());
        let resume=self.agent_resume.as_ref().and_then(|s|s.blackchpok_model_identity());
        let stop=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag=stop.clone();let ctx=ctx.clone();
        self.host_error=None;self.host_preference_candidate=None;
        match std::thread::Builder::new().name("blackchpok_host_prepare".into()).spawn(move||{
            let result=crate::blackchpok_host_admission::blackchpok_prepare_host(&path,root.as_deref(),resume,
                expected.as_ref().map(|p|p.digest),expected.as_ref().and_then(|p|p.context),
                expected.as_ref().and_then(|p|p.model_digest),selected_model.as_deref(),&flag);
            ctx.request_repaint();result
        }){
            Ok(worker)=>self.host_job=Some(BlackChpokHostJob{stop,worker}),
            Err(error)=>self.host_error=Some(error.kind()),
        }
    }
    fn blackchpok_poll_host(&mut self){
        #[cfg(all(windows,target_arch="x86_64"))]{
            if !self.host_job.as_ref().is_some_and(|job|job.worker.is_finished()){return;}
            let Some(job)=self.host_job.take()else{return;};
            let result=job.worker.join().unwrap_or_else(|_|Err(io::ErrorKind::Other.into()));
            // Cancellation consumes the preparation, not the queue or
            // an existing execution grant. No native model was loaded.
            if job.stop.load(std::sync::atomic::Ordering::Acquire){
                self.host_error=Some(io::ErrorKind::Interrupted);return;
            }
            self.host_error=result.and_then(|prepared|prepared.blackchpok_stage(self)).err().map(|e|e.kind());
        }
    }
    pub(crate) fn blackchpok_model_controls_reserved(&self)->bool{
        self.prepared_agent.is_some()||self.agent_worker.is_some()||self.blackchpok_host_busy()
    }
    // A busy inspector is a scheduling refusal, not a failed admission.
    // Preserve the one-shot grant until the explicit Start is possible.
    fn blackchpok_start_prepared_after_inspection(&mut self,inspection_busy:bool)->io::Result<()>{
        if inspection_busy{return Err(io::ErrorKind::WouldBlock.into());}
        self.blackchpok_start_prepared_agent()
    }
    // Host-supplied default location only; no directory creation or
    // queue opening until the user explicitly chooses it.
    pub(crate) fn blackchpok_set_default_parent(&mut self,parent:Option<PathBuf>){
        self.default_parent=parent.filter(|p|p.is_absolute()&&p.to_str().is_some());
    }
    fn blackchpok_can_select_history_scope(&self)->bool{
        !self.blackchpok_host_busy()&&self.queue.as_ref().is_some_and(|q|!q.blackchpok_storage_fault())
            &&self.prepared_agent.is_none()&&self.agent_resume.is_none()&&self.agent_worker.is_none()
            &&self.worker.is_none()&&self.staged.is_none()&&self.pending_goal.is_none()
            &&self.goal.trim().is_empty()&&self.agent_goal.trim().is_empty()
    }
    fn blackchpok_select_history_scope(&mut self,ticket:&BlackChpokTicket)->bool{
        if !self.blackchpok_can_select_history_scope(){return false;}
        let present=self.display_rows.as_ref().is_some_and(|rows|rows.iter().any(|row|{
            let task=&row.task;
            task.spec.id==ticket.id&&task.spec.chat_id==ticket.chat_id
                &&task.spec.workspace==ticket.workspace&&task.attempt==ticket.attempt
        }));
        let present=present||self.conversations.blackchpok_search_contains(ticket);
        if !present||!Path::new(&ticket.workspace).is_absolute()||ticket.chat_id.trim().is_empty(){
            return false;
        }
        // Selection is an inert draft, not admission. Enqueue and Start
        // still revalidate the current filesystem and exact queue scope.
        if self.workspace!=ticket.workspace||self.chat!=ticket.chat_id{
            self.conversations.blackchpok_reset_transcript();
        }
        self.workspace=ticket.workspace.clone();self.chat=ticket.chat_id.clone();self.workspace_scope=None;
        self.goal_notice=None;self.error=false;true
    }
    // Closing the window must not drop an owned queue writer while a
    // worker is settling a task or an ordinary draft.
    pub(crate) fn blackchpok_shutdown_busy(&self)->bool{
        self.worker.is_some()||self.agent_worker.is_some()||self.blackchpok_host_busy()
    }
    pub(crate) fn blackchpok_shutdown_has_draft(&self)->bool{
        !self.workbench_draft.trim().is_empty()||!self.goal.trim().is_empty()||!self.agent_goal.trim().is_empty()||self.pending_goal.is_some()
    }
    pub(crate) fn blackchpok_workbench_status<'a>(&self,lang:&'a BlackChpokLanguage)->&'a str{
        lang.blackchpok_text(match &self.agent_worker{
            Some(w) if w.blackchpok_stopping()=>"blackchpok_queue_agent_stopping",
            Some(w) if !w.blackchpok_idle()=>"blackchpok_wb_running",
            _=>"blackchpok_wb_waiting",
        })
    }
    pub(crate) fn blackchpok_workbench_composer(&mut self,ui:&mut egui::Ui,lang:&BlackChpokLanguage,accent:egui::Color32)->bool{
        let tr=|k|lang.blackchpok_text(k);
        let live=self.agent_worker.as_ref().is_some_and(|w|w.blackchpok_continuous()&&!w.blackchpok_stopping()&&!w.blackchpok_goal_pending());
        let can_send=live&&self.agent_goal.is_empty();
        let can_queue=self.blackchpok_can_select_history_scope()&&self.goal.is_empty()&&!self.chat.trim().is_empty()
            &&Path::new(&self.workspace).is_absolute()&&self.queue.as_ref().is_some_and(|q|!q.blackchpok_active_tasks().iter().any(|t|t.recovery_required));
        let mut open=false;
        egui::Frame::group(ui.style()).fill(ui.visuals().widgets.inactive.bg_fill).inner_margin(12.).show(ui,|ui|{
            ui.set_width(ui.available_width());
            let input_id=ui.id().with("blackchpok_chat_draft");
            let send_key=(can_send||can_queue)&&ui.memory(|m|m.has_focus(input_id))&&ui.input_mut(|i|!i.modifiers.shift&&i.consume_key(egui::Modifiers::NONE,egui::Key::Enter));
            ui.add(egui::TextEdit::multiline(&mut self.workbench_draft).id(input_id).frame(false).char_limit(8192)
                .font(egui::FontId::proportional(16.)).hint_text(tr("blackchpok_wb_message")).desired_width(f32::INFINITY).desired_rows(3));
            ui.horizontal_wrapped(|ui|{
                ui.weak(tr(if can_send{"blackchpok_wb_live"}else if can_queue{"blackchpok_chat_enter"}else{"blackchpok_wb_draft"}));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    let text=tr(if can_send{"blackchpok_wb_send"}else if can_queue{"blackchpok_chat_enqueue"}else{"blackchpok_panel_queue"});
                    let valid=!self.workbench_draft.trim().is_empty()&&self.workbench_draft.len()<=8192;
                    let fg=if ui.visuals().dark_mode{egui::Color32::BLACK}else{egui::Color32::WHITE};
                    if ui.add_enabled(!(can_send||can_queue)||valid,egui::Button::new(egui::RichText::new(text).color(fg)).fill(accent)).clicked()||(send_key&&valid){
                        if can_send{
                            if let Some(worker)=&mut self.agent_worker{
                                if worker.blackchpok_submit_goal(&self.workbench_draft){
                                    self.agent_goal=std::mem::take(&mut self.workbench_draft);
                                    self.agent_goal_notice=None;
                                }
                            }
                        }
                        if can_queue {
                            self.goal=std::mem::take(&mut self.workbench_draft);
                            if !self.blackchpok_submit_draft(ui.ctx()){
                                self.workbench_draft=std::mem::take(&mut self.goal);
                                open=true;
                            }else{ self.workbench_submission=true;self.task_page=0;self.history_exact=None; }
                        }else{open=true;}
                    }
                });
            });
        });
        open
    }
    pub(crate) fn blackchpok_begin_shutdown(&mut self){
        #[cfg(all(windows,target_arch="x86_64"))]{
            self.host_restore=None;
            if let Some(job)=&self.host_job{job.stop.store(true,std::sync::atomic::Ordering::Release);}
        }
        if let Some(worker)=self.agent_worker.as_mut(){worker.blackchpok_stop();}
    }

    pub(crate) fn blackchpok_stage_agent<M,F>(&mut self,workspace:PathBuf,chat:String,
        identity:BlackChpokV5SessionIdentity,factory:F,compiler:Option<BlackChpokWorkerCompiler>,
        research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let mode=if compiler.is_some(){BlackChpokPermissionMode::Workspace}else{BlackChpokPermissionMode::ReadOnly};
        let tools=BlackChpokWorkspaceTools::blackchpok_new_with_mode(&workspace,mode)
            .map_err(|_|io::ErrorKind::PermissionDenied)?;
        self.blackchpok_stage_agent_with_scope(workspace,chat,identity,factory,compiler,research,tools)
    }
    pub(crate) fn blackchpok_stage_agent_with_scope<M,F>(&mut self,workspace:PathBuf,chat:String,
        identity:BlackChpokV5SessionIdentity,factory:F,compiler:Option<BlackChpokWorkerCompiler>,
        research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,tools:BlackChpokWorkspaceTools)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let guardian=compiler.is_some();
        if !guardian&&research.is_some(){return Err(io::ErrorKind::PermissionDenied.into());}
        if self.prepared_agent.is_some()||self.agent_worker.is_some()||self.worker.is_some()
            ||self.staged.is_some()||self.pending_goal.is_some()
            ||!self.blackchpok_bound_first_draft()
            ||!blackchpok_draft_allows_start(&self.agent_goal,self.agent_resume.is_some())
            ||(!self.goal.trim().is_empty()&&!self.agent_goal.trim().is_empty())
            ||!workspace.is_absolute()||chat.trim().is_empty(){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let queue=self.queue.as_ref().ok_or(io::ErrorKind::NotFound)?;
        if queue.blackchpok_storage_fault()||queue.blackchpok_paused()
            ||queue.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mode=if guardian{BlackChpokPermissionMode::Workspace}else{BlackChpokPermissionMode::ReadOnly};
        if tools.blackchpok_workspace()!=workspace.as_path()||tools.blackchpok_mode()!=mode
            ||tools.blackchpok_verify_root().is_err(){return Err(io::ErrorKind::PermissionDenied.into());}
        // A draft left after a discarded or failed Start belongs to the
        // original retained workspace/chat, not a newly selected profile.
        if !self.goal.trim().is_empty()&&(self.workspace!=workspace.to_string_lossy()
            ||self.chat!=chat||self.workspace_scope.as_ref().is_none_or(|old|
                old.blackchpok_mode()!=mode||old.blackchpok_verify_root().is_err())){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let profile=queue.blackchpok_evidence_root();
        if workspace.starts_with(profile)||profile.starts_with(&workspace){return Err(io::ErrorKind::PermissionDenied.into());}
        let workspace_text=workspace.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        if queue.blackchpok_scope_conflict(&chat,workspace_text){return Err(io::ErrorKind::PermissionDenied.into());}
        let profile=compiler.as_ref().map(|backend|backend.blackchpok_check_admitted_workspace(&workspace)).transpose()?;
        if let Some(scope)=self.agent_resume.as_ref(){
            scope.blackchpok_check_queue_scope(queue,&workspace,&chat).map_err(|_|io::ErrorKind::PermissionDenied)?;
            if scope.blackchpok_model_identity()!=Some(identity)
                ||!scope.blackchpok_check_compiler_profile(profile){
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        let scope=workspace.clone();let session_chat=chat.clone();
        let research_enabled=research.is_some();
        let start=Box::new(move|panel:&mut Self,tools|
            panel.blackchpok_start_agent(scope,session_chat,factory,true,compiler,research,Some(identity),Some(tools)));
        self.workspace=workspace_text.to_owned();self.chat=chat.clone();
        self.workspace_scope=Some(std::sync::Arc::new(tools.clone()));
        self.prepared_agent=Some(BlackChpokPreparedAgent{workspace,chat,identity,guardian,research:research_enabled,tools,start});
        self.error=false;Ok(())
    }
    // Re-admission is supplied by the trusted host; the retained scope
    // determines the coordinates, never a new GUI workspace or chat.
    pub(crate) fn blackchpok_stage_resume<M,F>(&mut self,identity:BlackChpokV5SessionIdentity,
        factory:F,compiler:Option<BlackChpokWorkerCompiler>,
        research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let scope=self.agent_resume.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let workspace=scope.blackchpok_workspace().to_path_buf();
        let chat=scope.blackchpok_chat().to_owned();
        self.blackchpok_stage_agent(workspace,chat,identity,factory,compiler,research)
    }
    pub(crate) fn blackchpok_start_prepared_agent(&mut self)->io::Result<()>{
        if self.goal.len()>8192{return Err(io::ErrorKind::InvalidInput.into());}
        let prepared=self.prepared_agent.take().ok_or(io::ErrorKind::NotFound)?;
        #[cfg(all(windows,target_arch="x86_64"))]{self.host_preference_candidate=None;}
        // A failed start consumes the grant; no hidden retry or fallback.
        let result=prepared.tools.blackchpok_verify_root().map_err(|_|io::Error::from(io::ErrorKind::PermissionDenied))
            .and_then(|()|(prepared.start)(self,prepared.tools));
        if result.is_err(){self.error=true;}
        else if !self.goal.trim().is_empty(){
            // Submit only on the explicit Start action. The worker owns
            // the sole writer and acknowledges the durable enqueue.
            self.agent_goal=std::mem::take(&mut self.goal);
            let sent=self.agent_worker.as_mut().is_some_and(|worker|worker.blackchpok_submit_goal(&self.agent_goal));
            if !sent{self.agent_goal_notice=Some(false);}
        }else{self.goal.clear();}
        result
    }
    fn blackchpok_discard_prepared_agent(&mut self){
        self.prepared_agent=None;
        #[cfg(all(windows,target_arch="x86_64"))]{self.host_preference_candidate=None;}
    }
    #[cfg(all(test,windows))]
    pub(crate) fn blackchpok_physical_fixture(queue:BlackChpokNativeQueue)->Self{
        Self::blackchpok_from_owned_queue(queue)
    }
    #[cfg(all(test,windows))]
    pub(crate) fn blackchpok_take_physical_fixture_worker(&mut self)->BlackChpokAgentWorker{
        self.agent_worker.take().expect("admitted native worker")
    }
    /// Trusted host entry point only: the Model Hub's review result does
    /// not confer native admission. No default or scripted UI loader.
    pub(crate) fn blackchpok_start_readonly_agent<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,false,None,None,None,None)
    }
    pub(crate) fn blackchpok_start_continuous_agent<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,true,None,None,None,None)
    }
    /// Independently admitted continuous read-only native lane. Binding
    /// the exact pair cannot grant admission or any workspace effect.
    pub(crate) fn blackchpok_start_readonly_identified<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F,
        identity:BlackChpokV5SessionIdentity)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,true,None,None,Some(identity),None)
    }
    /// Resume only the retained read-only lane, using a new independently
    /// admitted factory. The worker checks all identity fields before load.
    pub(crate) fn blackchpok_resume_readonly_agent<M,F>(&mut self,factory:F,identity:BlackChpokV5SessionIdentity)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let scope=self.agent_resume.as_ref().ok_or(io::ErrorKind::NotFound)?;
        if scope.blackchpok_compiler_profile().is_some()
            ||scope.blackchpok_model_identity()!=Some(identity){return Err(io::ErrorKind::PermissionDenied.into());}
        let workspace=scope.blackchpok_workspace().to_path_buf();
        let chat=scope.blackchpok_chat().to_owned();
        self.blackchpok_start_agent(workspace,chat,factory,true,None,None,Some(identity),None)
    }
    /// Explicit trusted-host entry; model and isolated compiler admission
    /// are external prerequisites, not granted by the queue panel.
    pub(crate) fn blackchpok_start_guardian_agent<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F,
        compiler:BlackChpokWorkerCompiler)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,true,Some(compiler),None,None,None)
    }
    pub(crate) fn blackchpok_start_guardian_research_agent<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F,
        compiler:BlackChpokWorkerCompiler,research:crate::blackchpok_public_research::BlackChpokPublicResearch)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,true,Some(compiler),Some(research),None,None)
    }
    /// Host-supplied continuity metadata is not native admission.
    pub(crate) fn blackchpok_start_guardian_identified<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F,
        compiler:BlackChpokWorkerCompiler,research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,
        identity:BlackChpokV5SessionIdentity)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        self.blackchpok_start_agent(workspace,chat,factory,true,Some(compiler),research,Some(identity),None)
    }
    // Trusted host continuation: derive the exact prior coordinates rather
    // than accepting new workspace/chat inputs. The worker rechecks scope
    // and compiler identity; a fresh factory and backend are mandatory.
    pub(crate) fn blackchpok_resume_guardian_agent<M,F>(&mut self,factory:F,compiler:BlackChpokWorkerCompiler,
        research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,identity:Option<BlackChpokV5SessionIdentity>)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let scope=self.agent_resume.as_ref().ok_or(io::ErrorKind::NotFound)?;
        if scope.blackchpok_compiler_profile().is_none(){return Err(io::ErrorKind::PermissionDenied.into());}
        let workspace=scope.blackchpok_workspace().to_path_buf();
        let chat=scope.blackchpok_chat().to_owned();
        self.blackchpok_start_agent(workspace,chat,factory,true,Some(compiler),research,identity,None)
    }
    fn blackchpok_start_agent<M,F>(&mut self,workspace:PathBuf,chat:String,factory:F,continuous:bool,
        compiler:Option<BlackChpokWorkerCompiler>,research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,identity:Option<BlackChpokV5SessionIdentity>,
        tools:Option<BlackChpokWorkspaceTools>)->io::Result<()>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&std::sync::atomic::AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        if self.prepared_agent.is_some()||self.worker.is_some()||self.agent_worker.is_some()||self.staged.is_some()
            ||!workspace.is_absolute()||chat.trim().is_empty(){return Err(io::ErrorKind::PermissionDenied.into());}
        let queue=self.queue.as_ref().ok_or(io::ErrorKind::NotFound)?;
        if queue.blackchpok_storage_fault()||queue.blackchpok_paused()
            ||queue.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if self.agent_resume.is_some()&&!continuous{return Err(io::ErrorKind::PermissionDenied.into());}
        // A fresh session must not silently inherit an unacknowledged draft.
        if !blackchpok_draft_allows_start(&self.agent_goal,self.agent_resume.is_some()){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // The worker receives the queue only after the OS thread exists.
        // Preserve the previous scope and UI evidence on launch failure.
        let started=BlackChpokAgentWorker::blackchpok_start_owned_scoped(&mut self.queue,workspace,chat,factory,
            continuous,compiler,research,self.agent_resume.clone(),identity,tools);
        match started{
            Ok(worker)=>{
                self.inspection=None;self.history_view=None;self.display_rows=None;self.error=false;self.agent_status=None;
                self.agent_limit=None;self.agent_goal_notice=None;self.conversations.blackchpok_invalidate_search();self.agent_worker=Some(worker);Ok(())
            }
            Err(e)=>{self.error=true;Err(e)}
        }
    }
    fn blackchpok_poll_agent(&mut self){
        let exit=self.agent_worker.as_mut().and_then(BlackChpokAgentWorker::blackchpok_poll);
        if let Some(ack)=self.agent_worker.as_mut().and_then(BlackChpokAgentWorker::blackchpok_take_goal_ack){
            self.agent_goal_notice=Some(ack.is_ok());
            if ack.is_ok(){self.agent_goal.clear();}
        }
        if let Some(exit)=exit{self.blackchpok_accept_agent_exit(exit);}
    }
    fn blackchpok_accept_agent_exit(&mut self,exit:crate::blackchpok_agent_worker::BlackChpokWorkerExit){
            use crate::blackchpok_agent::BlackChpokAgentError as E;
            self.agent_limit=match exit.result{
                Err(E::StepLimit)=>Some("blackchpok_queue_step_limit"),
                Err(E::EditLimit)=>Some("blackchpok_queue_edit_limit"),
                Err(E::ContextFull)=>Some("blackchpok_queue_context_limit"),
                _=>None,
            };
            self.agent_worker=None;self.queue=exit.queue;
            self.agent_resume=exit.resume;
            if let Some(scope)=&self.agent_resume{
                self.workspace=scope.blackchpok_workspace().to_string_lossy().into_owned();
                self.workspace_scope=None;
                self.chat=scope.blackchpok_chat().to_owned();
            }
            match exit.result{
                Ok(status)=>{self.agent_status=Some(status);self.error=false;}
                Err(_)=>{self.agent_status=None;self.error=self.agent_limit.is_none();}
            }
    }
    #[cfg(all(test,windows))]
    pub(crate) fn blackchpok_return_physical_fixture_exit(&mut self,exit:crate::blackchpok_agent_worker::BlackChpokWorkerExit){
        self.blackchpok_accept_agent_exit(exit);
    }
    #[cfg(all(test,windows))]
    pub(crate) fn blackchpok_physical_fixture_enqueue_resume(&mut self,goal:String)->io::Result<()>{
        let scope=self.agent_resume.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let queue=self.queue.as_mut().ok_or(io::ErrorKind::NotFound)?;
        blackchpok_enqueue_scoped_goal(queue,scope.blackchpok_workspace(),scope.blackchpok_chat().to_owned(),goal,Some(scope))
    }
    fn blackchpok_io_started(&mut self,rx:Receiver<BlackChpokQueueReply>){
        self.error=false;
        self.inspection=None;
        self.history_view=None;
        self.display_rows=None;
        self.staged=None;
        self.stage_confirmed=false;
        self.conversations.blackchpok_invalidate_search();
        self.worker=Some(rx);
    }
    fn blackchpok_launch(&mut self,ctx:&egui::Context,work:impl FnOnce()->BlackChpokQueueReply+Send+'static){
        match blackchpok_spawn_io(&mut Some(()),ctx,move|()|work(),blackchpok_spawn_queue_io){
            Ok(rx)=>self.blackchpok_io_started(rx),Err(_)=>self.error=true,
        }
    }
    fn blackchpok_launch_queue(&mut self,ctx:&egui::Context,
        work:impl FnOnce(BlackChpokNativeQueue,Option<BlackChpokHistoryView>,Option<Vec<BlackChpokDisplayRow>>)
            ->BlackChpokQueueReply+Send+'static){
        let Some(queue)=self.queue.take()else{self.error=true;return;};
        let mut input=Some((queue,self.history_view.take(),self.display_rows.take()));
        match blackchpok_spawn_io(&mut input,ctx,move|(queue,history,rows)|work(queue,history,rows),blackchpok_spawn_queue_io){
            Ok(rx)=>self.blackchpok_io_started(rx),
            Err(_)=>{
                let (queue,history,rows)=input.expect("failed handoff retains input");
                self.queue=Some(queue);self.history_view=history;self.display_rows=rows;self.error=true;
            }
        }
    }
    fn blackchpok_ack_draft(&mut self,committed:bool){
        if let Some(submitted)=self.pending_goal.take(){
            self.goal_notice=Some(committed);
            if self.goal==submitted{
                if committed{self.goal.clear();}
                else if self.workbench_submission&&self.workbench_draft.is_empty(){
                    self.workbench_draft=std::mem::take(&mut self.goal);
                }
            }
            self.workbench_submission=false;
        }
    }
    fn blackchpok_submit_draft(&mut self,ctx:&egui::Context)->bool{
        if self.worker.is_some()||self.agent_worker.is_some()||self.pending_goal.is_some()
            ||self.goal.trim().is_empty()||self.goal.len()>8192||self.chat.trim().is_empty()
            ||!Path::new(&self.workspace).is_absolute()
            ||self.queue.as_ref().is_none_or(|q|q.blackchpok_storage_fault()
                ||q.blackchpok_active_tasks().iter().any(|t|t.recovery_required)){
            return false;
        }
        let root=PathBuf::from(&self.workspace);let chat=self.chat.trim().to_owned();
        let goal=self.goal.clone();let submitted=goal.clone();
        let resume=self.agent_resume.clone();let retained=self.workspace_scope.clone();
        self.blackchpok_launch_queue(ctx,move|mut queue,_,_|{
            let result=if let Some(tools)=retained{
                if tools.blackchpok_workspace()!=root.as_path(){
                    Err(io::ErrorKind::PermissionDenied.into())
                }else if let Some(scope)=resume.as_ref(){
                    scope.blackchpok_check_queue_scope(&queue,&root,&chat)
                        .map_err(|_|io::Error::from(io::ErrorKind::PermissionDenied))
                        .and_then(|()|blackchpok_enqueue_bound_goal(&mut queue,&tools,chat,goal))
                }else{blackchpok_enqueue_bound_goal(&mut queue,&tools,chat,goal)}
            }else{blackchpok_enqueue_scoped_goal(&mut queue,&root,chat,goal,resume.as_ref())};
            (Some(queue),result,None,None,None,None)
        });
        if self.worker.is_some(){
            self.pending_goal=Some(submitted);self.goal_notice=None;true
        }else{self.goal_notice=Some(false);false}
    }
    fn blackchpok_poll(&mut self){
        let Some(worker)=&self.worker else{return;};
        match worker.try_recv(){
            Ok((queue,result,inspection,staged,history,rows))=>{
                let committed=result.is_ok()&&queue.is_some();
                let chat_read=self.conversations.blackchpok_read_pending();
                self.queue=queue;self.error=result.is_err();
                if !chat_read{self.inspection=inspection;self.staged=staged;}
                self.history_view=history;
                self.display_rows=self.conversations.blackchpok_finish_search(rows,committed);
                if !chat_read{self.stage_confirmed=false;}
                self.worker=None;
                self.blackchpok_ack_draft(committed);
            }
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.worker=None;self.error=true;self.conversations.blackchpok_abort_search();self.blackchpok_ack_draft(false);
            }
            Err(mpsc::TryRecvError::Empty)=>(),
        }
    }
    pub(crate) fn blackchpok_tick(&mut self,ctx:&egui::Context){
        self.blackchpok_poll();self.blackchpok_poll_agent();self.blackchpok_poll_host();
        #[cfg(all(windows,target_arch="x86_64"))]
        if let Some(expected)=self.host_restore.take(){
            // One preparation per explicit remembered preference and app
            // launch. Never load the model or dispatch a task implicitly.
            self.blackchpok_start_host_preparation(ctx,Some(expected),None);
        }
        if self.agent_worker.is_some()||self.worker.is_some()||self.blackchpok_host_busy(){ctx.request_repaint_after(std::time::Duration::from_millis(100));}
    }
    pub(crate) fn blackchpok_show_global_status(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage)->bool{
        let tr=|key:&str|language.blackchpok_text(key);
        if self.blackchpok_host_busy(){
            ui.label(tr("blackchpok_host_preparing"));
            return ui.button(tr("blackchpok_queue_show")).clicked();
        }
        if self.prepared_agent.is_some(){
            ui.label(tr("blackchpok_queue_prepared"));
            return ui.button(tr("blackchpok_queue_show")).clicked();
        }
        let Some(worker)=&mut self.agent_worker else{
            let status=self.agent_status.map(blackchpok_worker_status_key).or(self.agent_limit);
            let draft=!self.agent_goal.trim().is_empty()||!self.goal.trim().is_empty();
            if let Some(key)=status{ui.label(tr(key));}
            if self.error{ui.label(tr("blackchpok_queue_error"));}
            if draft{ui.label(tr("blackchpok_queue_draft_unsaved"));}
            if self.agent_resume.is_some()&&self.agent_status.is_none(){ui.label(tr("blackchpok_queue_resume_scope_notice"));}
            if self.worker.is_some(){ui.label(tr("blackchpok_queue_busy"));}
            return (status.is_some()||self.error||draft||self.agent_resume.is_some()||self.worker.is_some())
                &&ui.button(tr("blackchpok_queue_show")).clicked();
        };
        ui.label(tr(if worker.blackchpok_stopping(){"blackchpok_queue_agent_stopping"}
            else if worker.blackchpok_review().is_some(){"blackchpok_queue_agent_review"}
            else if worker.blackchpok_idle(){"blackchpok_queue_agent_idle"}else{"blackchpok_queue_agent_running"}));
        let show=ui.button(tr("blackchpok_queue_show")).clicked();
        if ui.add_enabled(!worker.blackchpok_stopping(),egui::Button::new(tr("blackchpok_queue_agent_stop"))).clicked(){
            worker.blackchpok_stop();
        }
        show
    }
    pub(crate) fn blackchpok_show_model_review(&self,ui:&mut egui::Ui,language:&BlackChpokLanguage,
        review:Option<crate::blackchpok_runtime_bundle::BlackChpokV5PairReview>){
        if self.blackchpok_host_busy()||self.prepared_agent.is_some()||self.queue.is_none()||self.agent_worker.is_some()||self.worker.is_some()||self.staged.is_some(){return;}
        if let Some(review)=review{
            ui.collapsing(language.blackchpok_text("blackchpok_queue_model_review"),|ui|{
                crate::blackchpok_model_hub::BlackChpokModelHub::blackchpok_show_review_observation(ui,language,review);
                if let Some(identity)=self.agent_resume.as_ref().and_then(|scope|scope.blackchpok_model_identity()){
                    if !identity.blackchpok_matches_pair(review.bundle_digest,review.model_digest){
                        ui.weak(language.blackchpok_text("blackchpok_queue_resume_model_mismatch"));
                    }
                }
                ui.weak(language.blackchpok_text("blackchpok_queue_model_review_blocked"));
            });
        }
    }
    fn blackchpok_select_editor_scope(&mut self,tools:std::sync::Arc<BlackChpokWorkspaceTools>)->bool{
        if !self.blackchpok_can_select_history_scope(){return false;}
        let Some(root)=tools.blackchpok_workspace().to_str().filter(|s|s.len()<=4096)else{return false;};
        self.workspace=root.to_owned();self.workspace_scope=Some(tools);true
    }
    pub(crate) fn blackchpok_offer_workspace(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,scope:Option<std::sync::Arc<BlackChpokWorkspaceTools>>){
        if !self.blackchpok_can_select_history_scope(){return;}
        let Some(tools)=scope else{return;};
        let Some(root)=tools.blackchpok_workspace().to_str()else{return;};
        if (self.workspace!=root||self.workspace_scope.as_ref().is_none_or(|current|!std::sync::Arc::ptr_eq(current,&tools)))
            &&ui.button(language.blackchpok_text("blackchpok_queue_use_workspace")).clicked(){
            // Transfer the retained directory identity, not merely its
            // name. The enqueue worker verifies it again before writing.
            let _=self.blackchpok_select_editor_scope(tools);
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage,inspection_busy:bool,
        remembered:&mut Option<crate::blackchpok_preferences::BlackChpokHostPreference>,selected_model:Option<PathBuf>){
        #[cfg(not(all(windows,target_arch="x86_64")))]
        let _=(remembered,selected_model);
        self.blackchpok_poll();
        self.blackchpok_poll_agent();self.blackchpok_poll_host();
        let tr=|key:&str|language.blackchpok_text(key);
        #[cfg(all(windows,target_arch="x86_64"))]{
            if let Some(job)=&self.host_job{
                ui.spinner();ui.label(tr("blackchpok_host_preparing"));
                if ui.button(tr("blackchpok_host_cancel")).clicked(){job.stop.store(true,std::sync::atomic::Ordering::Release);}
                return;
            }
            if self.prepared_agent.is_none()&&self.agent_worker.is_none()&&self.worker.is_none()&&self.staged.is_none(){
                ui.collapsing(tr("blackchpok_host_profile"),|ui|{
                    ui.weak(tr("blackchpok_host_profile_notice"));
                    if let Some(saved)=remembered.as_ref(){
                        ui.label(tr("blackchpok_host_remembered"));
                        ui.add(egui::Label::new(saved.path.as_str()).selectable(true));
                        if ui.button(tr("blackchpok_host_forget")).clicked(){*remembered=None;}
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.host_profile).char_limit(4096)
                        .hint_text(tr("blackchpok_host_profile_path")).desired_width(f32::INFINITY));
                    let ready=!inspection_busy&&Path::new(&self.host_profile).is_absolute()
                        &&self.pending_goal.is_none()&&self.blackchpok_bound_first_draft()
                        &&blackchpok_draft_allows_start(&self.agent_goal,self.agent_resume.is_some())
                        &&(self.goal.trim().is_empty()||self.agent_goal.trim().is_empty());
                    if ui.add_enabled(ready,egui::Button::new(tr("blackchpok_host_prepare"))).clicked(){
                        let expected=remembered.as_ref().filter(|p|p.path==self.host_profile).cloned();
                        self.blackchpok_start_host_preparation(ui.ctx(),expected,None);
                    }
                    if let Some(path)=selected_model.as_ref(){
                        if ui.add_enabled(ready&&!self.blackchpok_host_busy()&&self.agent_resume.is_none(),
                            egui::Button::new(tr("blackchpok_host_use_selected_model"))).clicked(){
                            let expected=remembered.as_ref().filter(|p|p.path==self.host_profile).cloned();
                            self.blackchpok_start_host_preparation(ui.ctx(),expected,Some(path.clone()));
                        }
                        ui.weak(tr("blackchpok_host_model_selection_notice"));
                    }
                    if let Some(error)=self.host_error{
                        ui.label(tr(if error==io::ErrorKind::PermissionDenied{"blackchpok_host_not_admitted"}
                            else if error==io::ErrorKind::Interrupted{"blackchpok_host_cancelled"}
                            else if error==io::ErrorKind::Unsupported{"blackchpok_v5_cpu_incompatible"}
                            else if error==io::ErrorKind::WouldBlock{"blackchpok_host_ram_unavailable"}
                            else{"blackchpok_host_prepare_failed"}));
                    }
                });
                if self.blackchpok_host_busy(){return;}
            }
        }
        if let Some(prepared)=self.prepared_agent.as_ref(){
            ui.label(tr("blackchpok_queue_prepared"));
            ui.label(prepared.workspace.display().to_string());
            ui.label(&prepared.chat);
            ui.label(format!("{}: {}",tr("blackchpok_model_profile_context"),prepared.identity.context));
            ui.label(tr(if prepared.guardian{"blackchpok_queue_prepared_guardian"}else{"blackchpok_queue_prepared_readonly"}));
            ui.monospace(format!("SHA-256: {}",crate::blackchpok_os_sha256::blackchpok_hex_sha256(prepared.identity.model_digest)));
            if prepared.research{ui.label(tr("blackchpok_host_research_enabled"));}
            #[cfg(all(windows,target_arch="x86_64"))]
            if let Some(candidate)=self.host_preference_candidate.as_ref(){
                if remembered.as_ref()==Some(candidate){
                    if ui.button(tr("blackchpok_host_forget")).clicked(){*remembered=None;}
                }else if ui.button(tr("blackchpok_host_remember")).clicked(){
                    *remembered=Some(candidate.clone());
                }
                ui.weak(tr("blackchpok_host_remember_notice"));
            }
            if self.agent_goal.trim().is_empty(){
                ui.add(egui::TextEdit::multiline(&mut self.goal).char_limit(8192).desired_rows(2)
                    .hint_text(tr("blackchpok_host_initial_goal")).desired_width(f32::INFINITY));
            }else{
                ui.weak(tr("blackchpok_queue_resume_unsaved_notice"));
                ui.add(egui::Label::new(self.agent_goal.as_str()).selectable(true));
            }
            if inspection_busy{ui.label(tr("blackchpok_queue_wait_model_inspection"));}
            let start=ui.add_enabled(!inspection_busy&&self.goal.len()<=8192,egui::Button::new(tr("blackchpok_queue_prepared_start"))).clicked();
            let discard=ui.button(tr("blackchpok_queue_prepared_discard")).clicked();
            if discard{self.blackchpok_discard_prepared_agent();}
            else if start{let _=self.blackchpok_start_prepared_after_inspection(inspection_busy);}
            return;
        }
        if let Some(saved)=self.goal_notice{
            ui.label(tr(if saved{"blackchpok_queue_draft_saved"}else{"blackchpok_queue_agent_goal_failed"}));
        }
        if let Some(accepted)=self.agent_goal_notice{
            ui.label(tr(if accepted{"blackchpok_queue_agent_goal_saved"}else{"blackchpok_queue_agent_goal_failed"}));
        }
        if let Some(worker)=&mut self.agent_worker{
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            ui.label(tr(if worker.blackchpok_stopping(){"blackchpok_queue_agent_stopping"}
                else if worker.blackchpok_idle(){"blackchpok_queue_agent_idle"}
                else{"blackchpok_queue_agent_running"}));
            if let Some(stats)=worker.blackchpok_metrics(){
                use crate::blackchpok_host_memory::BlackChpokMemoryPressure as P;
                if stats.model_loading{ui.label(tr("blackchpok_queue_agent_model_loading"));}
                else if stats.model_resident{ui.label(tr("blackchpok_queue_agent_model_resident"));}
                if !worker.blackchpok_stopping()&&stats.memory_pressure==P::Hold{
                    ui.label(tr("blackchpok_queue_agent_memory_hold"));
                }
                ui.collapsing(tr("blackchpok_queue_agent_metrics"),|ui|{
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_loads"),stats.model_loads));
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_completed"),stats.accepted_tasks));
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_reviews"),stats.review_count));
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_cpu_observed"),
                        stats.cpu_busy_percent.map_or_else(||"?".into(),|n|format!("{n}%"))));
                    if stats.cpu_paced{ui.label(tr("blackchpok_queue_agent_cpu_paced"));}
                    let mib=|bytes:Option<u64>|bytes.map_or_else(||"?".into(),|n|format!("{}",n/1048576));
                    ui.label(format!("{}: {} MiB",tr("blackchpok_queue_agent_ram_observed"),mib(stats.memory.available_bytes)));
                    ui.label(format!("{}: {} MiB",tr("blackchpok_model_ram_reserve"),mib(stats.memory.blackchpok_model_ram_reserve())));
                    if let Some(model)=stats.model{
                        ui.label(format!("{}: {}",tr("blackchpok_queue_agent_prompt_tokens"),model.prompt_tokens));
                        ui.label(format!("{}: {}",tr("blackchpok_queue_agent_generated_tokens"),model.generated_tokens));
                        ui.label(format!("{}: {}",tr("blackchpok_queue_agent_cached_tokens"),model.cached_tokens));
                        ui.label(format!("{}: {}",tr("blackchpok_queue_agent_generation_rate"),
                            model.blackchpok_completed_tokens_per_second().map_or_else(||"?".into(),|n|format!("{n:.2}"))));
                    }
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_retrieved_excerpts"),stats.retrieved_excerpts));
                    ui.label(format!("{}: {}",tr("blackchpok_queue_agent_research_documents"),stats.research_documents));
                    if stats.research_offline{ui.weak(tr("blackchpok_queue_agent_research_offline"));}
                });
            }
            if worker.blackchpok_continuous(){
                ui.add_enabled(!worker.blackchpok_goal_pending()&&!worker.blackchpok_stopping(),
                    egui::TextEdit::multiline(&mut self.agent_goal).char_limit(8192).desired_rows(2)
                        .hint_text(tr("blackchpok_queue_agent_hot_goal")).desired_width(f32::INFINITY));
                if ui.add_enabled(!worker.blackchpok_goal_pending()&&!worker.blackchpok_stopping()
                    &&!self.agent_goal.trim().is_empty()&&self.agent_goal.len()<=8192,
                    egui::Button::new(tr("blackchpok_queue_agent_add_goal"))).clicked(){
                    if worker.blackchpok_submit_goal(&self.agent_goal){self.agent_goal_notice=None;}
                }
                if worker.blackchpok_goal_pending(){ui.label(tr("blackchpok_queue_agent_goal_pending"));}
            }
            if let Some(review)=worker.blackchpok_review(){
                let edit=worker.blackchpok_review_is_edit();
                ui.label(tr(if edit{"blackchpok_queue_agent_edit_review"}else{"blackchpok_queue_agent_review"}));
                egui::ScrollArea::vertical().id_salt("blackchpok_worker_review").max_height(320.0).show(ui,|ui|{
                    ui.add(egui::Label::new(review).selectable(true));
                });
                ui.horizontal_wrapped(|ui|{
                    if ui.button(tr(if edit{"blackchpok_queue_agent_apply_edit"}else{"blackchpok_queue_agent_accept"})).clicked(){
                        worker.blackchpok_accept();
                    }
                    if edit&&ui.button(tr("blackchpok_queue_agent_reject_edit")).clicked(){
                        worker.blackchpok_reject_edit();
                    }
                });
            }
            if ui.add_enabled(!worker.blackchpok_stopping(),egui::Button::new(tr("blackchpok_queue_agent_stop"))).clicked(){
                worker.blackchpok_stop();
            }
            return;
        }
        if let Some(status)=self.agent_status{ui.label(tr(blackchpok_worker_status_key(status)));}
        // A worker can exit without a queue or a resumable scope.
        // Keep text visible, never retry or enqueue it automatically.
        if !self.agent_goal.trim().is_empty(){
            ui.weak(tr("blackchpok_queue_resume_unsaved_notice"));
            ui.add(egui::Label::new(self.agent_goal.as_str()).selectable(true));
            if self.agent_resume.is_some()&&self.queue.is_some()&&self.goal.is_empty()
                &&ui.button(tr("blackchpok_queue_resume_unsaved_copy")).clicked(){
                self.goal=std::mem::take(&mut self.agent_goal);
                self.agent_goal_notice=None;
            }
            if !self.agent_goal.is_empty()&&ui.button(tr("blackchpok_queue_draft_discard")).clicked(){
                self.agent_goal.clear();self.agent_goal_notice=None;
            }
        }
        let busy=self.worker.is_some();
        ui.label(tr("blackchpok_queue_notice"));
        if let Some(key)=self.agent_limit{ui.label(tr(key));} if self.error{ui.label(tr("blackchpok_queue_error"));}
        if busy{ui.label(tr("blackchpok_queue_busy"));return;}
        if self.queue.is_none(){
            if let Some(review)=&self.staged{
                ui.label(egui::RichText::new(tr("blackchpok_queue_stage_title")).strong());
                ui.add(egui::Label::new(review.blackchpok_root().display().to_string()).selectable(true));
                ui.label(format!("{}: {}",tr("blackchpok_queue_stage_committed"),review.committed_generation));
                let staged_generation=review.staged_generation.map(|n|n.to_string())
                    .unwrap_or_else(||tr("blackchpok_queue_stage_invalid").to_owned());
                ui.label(format!("{}: {} ({} B)",tr("blackchpok_queue_stage_candidate"),staged_generation,review.staged_bytes));
                if let Some(bytes)=review.recovery_bytes{
                    ui.label(format!("{}: {bytes} B",tr("blackchpok_queue_stage_prior")));
                }
                ui.label(tr("blackchpok_queue_stage_notice"));
                ui.checkbox(&mut self.stage_confirmed,tr("blackchpok_queue_stage_confirm"));
                let apply=ui.add_enabled(self.stage_confirmed,egui::Button::new(tr("blackchpok_queue_stage_apply"))).clicked();
                let cancel=ui.button(tr("blackchpok_queue_stage_cancel")).clicked();
                if cancel{
                    self.staged=None;self.stage_confirmed=false;
                }else if apply{
                    let confirmed=self.stage_confirmed;
                    match blackchpok_spawn_io(&mut self.staged,ui.ctx(),move|review|match blackchpok_confirm_profile_stage(review,confirmed){
                        Ok(queue)=>(Some(queue),Ok(()),None,None,None,None),Err(e)=>(None,Err(e),None,None,None,None),
                    },blackchpok_spawn_queue_io){
                        Ok(rx)=>self.blackchpok_io_started(rx),Err(_)=>self.error=true,
                    }
                }
                return;
            }
            if let Some(parent)=self.default_parent.clone(){
                ui.label(tr("blackchpok_queue_default_location"));
                ui.add(egui::Label::new(parent.display().to_string()).selectable(true));
                if ui.button(tr("blackchpok_queue_default_open")).clicked(){
                    self.parent=parent.to_string_lossy().into_owned();
                    self.blackchpok_launch(ui.ctx(),move||match blackchpok_open_default_profile(&parent){
                        Ok(queue)=>(Some(queue),Ok(()),None,None,None,None),
                        Err(e)=>(None,Err(e),None,None,None,None),
                    });
                    return;
                }
                ui.separator();
            }
            ui.add(egui::TextEdit::singleline(&mut self.parent).char_limit(4096)
                .hint_text(tr("blackchpok_queue_parent")).desired_width(f32::INFINITY));
            let valid=Path::new(&self.parent).is_absolute();
            if ui.add_enabled(valid,egui::Button::new(tr("blackchpok_queue_open"))).clicked(){
                let parent=PathBuf::from(&self.parent);
                self.blackchpok_launch(ui.ctx(),move||match blackchpok_open_profile(&parent){
                    Ok(queue)=>(Some(queue),Ok(()),None,None,None,None),Err(e)=>(None,Err(e),None,None,None,None),
                });
                return;
            }
            if ui.add_enabled(valid,egui::Button::new(tr("blackchpok_queue_stage_inspect"))).clicked(){
                let parent=PathBuf::from(&self.parent);
                self.blackchpok_launch(ui.ctx(),move||match blackchpok_inspect_profile_stage(&parent){
                    Ok(review)=>(None,Ok(()),None,Some(review),None,None),Err(e)=>(None,Err(e),None,None,None,None),
                });
            }
            return;
        }
        let queue=self.queue.as_ref().unwrap();
        let paused=queue.blackchpok_paused();
        let recovery=queue.blackchpok_active_tasks().iter().any(|task|task.recovery_required);
        let fault=queue.blackchpok_storage_fault();
        ui.horizontal_wrapped(|ui|{
            ui.label(format!("{}: {}",tr("blackchpok_queue_total"),queue.blackchpok_task_count()));
            if paused{ui.label(tr("blackchpok_queue_paused"));}
            if recovery||fault{ui.label(tr("blackchpok_queue_fenced"));}
        });
        let mut pause=false;let mut close=false;
        ui.horizontal_wrapped(|ui|{
            pause=ui.add_enabled(!fault&&!recovery,egui::Button::new(tr(if paused{"blackchpok_queue_resume"}else{"blackchpok_queue_pause"}))).clicked();
            close=ui.add_enabled(self.agent_goal.trim().is_empty()&&self.goal.trim().is_empty(),
                egui::Button::new(tr("blackchpok_queue_close"))).clicked();
        });
        if close{self.conversations=Default::default();self.queue=None;self.agent_status=None;self.agent_limit=None;self.agent_resume=None;self.agent_goal.clear();self.agent_goal_notice=None;self.goal_notice=None;self.inspection=None;self.history_view=None;self.inspection_pages.clear();self.display_rows=None;self.task_page=0;self.history_id.clear();self.history_exact=None;self.goal.clear();self.workspace.clear();self.workspace_scope=None;self.chat.clear();return;}
        if pause{
            self.blackchpok_launch_queue(ui.ctx(),move|mut queue,_,_|{let result=queue.blackchpok_set_paused(!paused);(Some(queue),result,None,None,None,None)});
            return;
        }
        if let Some(scope)=&self.agent_resume{
            ui.weak(tr("blackchpok_queue_resume_scope_notice"));
            if let Some(identity)=scope.blackchpok_model_identity(){
                ui.collapsing(tr("blackchpok_queue_resume_model_identity"),|ui|{
                    ui.add(egui::Label::new(format!("Bundle SHA-256: {}",crate::blackchpok_os_sha256::blackchpok_hex_sha256(identity.bundle_digest))).selectable(true));
                    ui.add(egui::Label::new(format!("GGUF SHA-256: {}",crate::blackchpok_os_sha256::blackchpok_hex_sha256(identity.model_digest))).selectable(true));
                    ui.label(format!("{}: {}",tr("blackchpok_model_auto_generation"),identity.context));
                });
            }
            if let Some(profile)=scope.blackchpok_compiler_profile(){
                ui.collapsing(tr("blackchpok_queue_resume_compiler_profile"),|ui|{
                    ui.add(egui::Label::new(profile).selectable(true));
                });
            }
            if ui.add_enabled(self.goal.trim().is_empty()&&self.agent_goal.trim().is_empty(),
                egui::Button::new(tr("blackchpok_queue_resume_scope_discard"))).clicked(){
                self.agent_resume=None;self.agent_status=None;self.agent_limit=None;
            }
        }
        let scope_locked=self.agent_resume.is_some()||!self.goal.trim().is_empty()||!self.agent_goal.trim().is_empty();
        if scope_locked&&self.agent_resume.is_none(){ui.weak(tr("blackchpok_queue_draft_scope_locked"));}
        if ui.add_enabled(!scope_locked,egui::TextEdit::singleline(&mut self.workspace).char_limit(4096)
            .hint_text(tr("blackchpok_queue_workspace")).desired_width(f32::INFINITY)).changed(){self.workspace_scope=None;}
        ui.add_enabled(!scope_locked,egui::TextEdit::singleline(&mut self.chat).char_limit(64).hint_text(tr("blackchpok_queue_chat")).desired_width(f32::INFINITY));
        let ready=Path::new(&self.workspace).is_absolute()&&!self.chat.trim().is_empty();
        if ready&&!self.workbench_draft.trim().is_empty()&&self.goal.is_empty()&&self.pending_goal.is_none()
            &&ui.button(tr("blackchpok_wb_transfer")).clicked(){
            self.goal=std::mem::take(&mut self.workbench_draft);
            self.goal_notice=None;
        }
        if ui.add_enabled(ready||!self.goal.is_empty(),egui::TextEdit::multiline(&mut self.goal).char_limit(8192).desired_rows(2)
            .hint_text(tr("blackchpok_queue_goal")).desired_width(f32::INFINITY)).changed(){
            self.goal_notice=None;
        }
        let mut submit=false;
        ui.horizontal_wrapped(|ui|{
            submit=ui.add_enabled(!fault&&!recovery&&Path::new(&self.workspace).is_absolute()
                &&!self.chat.trim().is_empty()&&!self.goal.trim().is_empty()&&self.goal.len()<=8192,
                egui::Button::new(tr("blackchpok_queue_add"))).clicked();
            if ui.add_enabled(!self.goal.is_empty(),egui::Button::new(tr("blackchpok_queue_draft_clear"))).clicked(){
                self.goal.clear();self.goal_notice=None;
            }
        });
        if submit{
            self.blackchpok_submit_draft(ui.ctx());
            return;
        }
        let queue=self.queue.as_ref().unwrap();
        let mut request=None;
        // Bounded rendering of the entire retained task history, not
        // just the most recent 100. No extra disk write on navigation.
        const BLACKCHPOK_TASKS_PER_PAGE:usize=32;
        let page_count=queue.blackchpok_task_count().div_ceil(BLACKCHPOK_TASKS_PER_PAGE).max(1);
        let previous_page=self.task_page;
        self.task_page=self.task_page.min(page_count-1);
        let mut refresh=false;
        ui.horizontal_wrapped(|ui|{
            ui.add(egui::TextEdit::singleline(&mut self.history_id).char_limit(256)
                .hint_text(tr("blackchpok_queue_history_id")));
            if ui.add_enabled(!fault&&!self.history_id.trim().is_empty()&&self.history_id.len()<=256,
                egui::Button::new(tr("blackchpok_queue_history_find"))).clicked(){
                self.history_exact=Some(self.history_id.clone());refresh=true;
            }
            if self.history_exact.is_some()&&ui.button(tr("blackchpok_queue_history_all")).clicked(){
                self.history_exact=None;refresh=true;
            }
        });
        if let Some(id)=&self.history_exact{
            ui.add(egui::Label::new(format!("{}: {id}",tr("blackchpok_queue_history_exact"))).selectable(true));
        }else{
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.task_page>0,egui::Button::new(tr("blackchpok_queue_previous"))).clicked(){self.task_page-=1;}
                ui.label(format!("{}: {} / {}",tr("blackchpok_queue_history_page"),self.task_page+1,page_count));
                if ui.add_enabled(self.task_page+1<page_count,egui::Button::new(tr("blackchpok_queue_next"))).clicked(){self.task_page+=1;}
            });
        }
        if refresh||self.task_page!=previous_page{
            self.history_view=None;self.display_rows=None;self.inspection_pages.clear();self.inspection=None;
        }
        if self.display_rows.is_none(){
            self.blackchpok_load_page(ui.ctx());
            return;
        }
        if self.history_exact.is_some()&&!self.error&&self.display_rows.as_ref().is_some_and(Vec::is_empty){
            ui.weak(tr("blackchpok_queue_history_missing"));
        }
        let can_select=self.blackchpok_can_select_history_scope();
        let mut selected_scope=None;
        let inspection=&self.inspection;
        let pages=&mut self.inspection_pages;
        let mut history_request=None;
        for row in self.display_rows.as_ref().unwrap(){
            let task=&row.task;
            let status=tr(match task.status{
                BlackChpokTaskStatus::Pending=>"blackchpok_queue_pending",BlackChpokTaskStatus::Active=>"blackchpok_queue_active",
                BlackChpokTaskStatus::Done=>"blackchpok_queue_done",BlackChpokTaskStatus::Failed=>"blackchpok_queue_failed",
                BlackChpokTaskStatus::Paused=>"blackchpok_queue_paused",BlackChpokTaskStatus::Cancelled=>"blackchpok_queue_cancelled",
            });
            ui.add(egui::Label::new(format!("{} · {} · {}",task.spec.id,status,task.spec.chat_id)).selectable(true));
            let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),workspace:task.spec.workspace.clone(),attempt:task.attempt};
            ui.push_id(("blackchpok_chat_select",&task.spec.id),|ui|{
                if ui.add_enabled(can_select,egui::Button::new(tr("blackchpok_queue_select_conversation"))).clicked(){
                    selected_scope=Some(ticket.clone());
                }
            });
            if !task.spec.goal.is_empty(){
                ui.label(task.spec.goal.chars().take(256).collect::<String>());
            }else if let Some(goal)=self.history_view.as_ref().filter(|v|v.ticket==ticket).and_then(|v|v.goal.as_deref()){
                ui.push_id(("blackchpok_archived_goal",&task.spec.id),|ui|{
                    egui::ScrollArea::vertical().id_salt("blackchpok_goal_text").max_height(180.0).show(ui,|ui|{
                        ui.add(egui::Label::new(goal).selectable(true));
                    });
                });
            }else if ui.add_enabled(!fault,egui::Button::new(tr("blackchpok_queue_load_goal"))).clicked(){
                history_request=Some((ticket,BlackChpokHistoryRequest::Spec));
            }
            if task.status==BlackChpokTaskStatus::Done&&!task.recovery_required&&!fault&&row.result_len!=0{
                // Cold content is loaded only on explicit expansion action,
                // on the existing I/O worker, never every repaint.
                let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),workspace:task.spec.workspace.clone(),attempt:task.attempt};
                ui.push_id(&task.spec.id,|ui|{
                    ui.collapsing(tr("blackchpok_queue_result"),|ui|{
                        if !row.cold{
                            ui.add(egui::Label::new(task.result.as_str()).selectable(true));
                        }else if let Some(result)=self.history_view.as_ref().filter(|v|v.ticket==ticket).and_then(|v|v.result.as_deref()){
                            ui.add(egui::Label::new(result).selectable(true));
                        }else if ui.button(tr("blackchpok_queue_load_result")).clicked(){
                            history_request=Some((ticket,BlackChpokHistoryRequest::Result));
                        }
                    });
                });
            }
            let dependency_count=row.dependency_count;
            if dependency_count!=0{
                ui.push_id(("blackchpok_dependencies",&task.spec.id),|ui|{
                    ui.collapsing(format!("{}: {dependency_count}",tr("blackchpok_queue_dependencies")),|ui|{
                        let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),
                            workspace:task.spec.workspace.clone(),attempt:task.attempt};
                        let loaded=self.history_view.as_ref().filter(|v|v.ticket==ticket).and_then(|v|v.dependencies.as_deref());
                        let deps=if !task.spec.dependencies.is_empty(){Some(task.spec.dependencies.as_slice())}else{loaded};
                        if let Some(deps)=deps{
                            let row_height=ui.text_style_height(&egui::TextStyle::Body);
                            egui::ScrollArea::vertical().id_salt("blackchpok_dependency_list").max_height(160.0).show_rows(ui,
                                row_height,deps.len(),|ui,range|{
                                    for i in range{ui.add(egui::Label::new(deps[i].as_str()).selectable(true));}
                                });
                        }else if ui.button(tr("blackchpok_queue_load_dependencies")).clicked(){
                            history_request=Some((ticket,BlackChpokHistoryRequest::Spec));
                        }
                    });
                });
            }
            if task.recovery_required{ui.label(tr("blackchpok_queue_fenced"));}
            if !fault && task.attempt!=0{
                ui.push_id(("blackchpok_guardian",&task.spec.id),|ui|{
                    ui.collapsing(tr("blackchpok_queue_guardian_evidence"),|ui|{
                        ui.label(tr("blackchpok_queue_evidence_notice"));
                        ui.add(egui::Label::new(task.spec.workspace.as_str()).selectable(true));
                        let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),workspace:task.spec.workspace.clone(),attempt:task.attempt};
                        let Some(summary)=task.blackchpok_journal_summary()else{
                            ui.label(tr("blackchpok_queue_journal_missing"));return;
                        };
                        for (key,count) in [
                            ("blackchpok_queue_operation_pending",summary.pending),
                            ("blackchpok_queue_operation_effect",summary.confirmed_effect),
                            ("blackchpok_queue_operation_no_effect",summary.confirmed_no_effect),
                            ("blackchpok_queue_operation_uncertain",summary.uncertain)]{
                            ui.label(format!("{}: {count}",tr(key)));
                        }
                        let rows=task.blackchpok_receipts().or_else(||self.history_view.as_ref()
                            .filter(|v|v.ticket==ticket).and_then(|v|v.receipts.as_deref()));
                        let Some(rows)=rows else{
                            if ui.button(tr("blackchpok_queue_load_journal")).clicked(){history_request=Some((ticket,BlackChpokHistoryRequest::Journal));}
                            return;
                        };
                        if rows.is_empty(){ui.label(tr("blackchpok_queue_journal_empty"));return;}
                        let page_count=rows.len().div_ceil(BLACKCHPOK_RECEIPTS_PER_PAGE);
                        let page=pages.entry(task.spec.id.clone()).or_insert(0);
                        *page=(*page).min(page_count-1);
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(*page>0,egui::Button::new(tr("blackchpok_queue_previous"))).clicked(){*page-=1;}
                            ui.label(format!("{} / {}",*page+1,page_count));
                            if ui.add_enabled(*page+1<page_count,egui::Button::new(tr("blackchpok_queue_next"))).clicked(){*page+=1;}
                        });
                        for row in rows.iter().skip(*page*BLACKCHPOK_RECEIPTS_PER_PAGE).take(BLACKCHPOK_RECEIPTS_PER_PAGE){
                            ui.push_id(row.id,|ui|{
                                let id=row.id.iter().map(|b|format!("{b:02x}")).collect::<Vec<_>>().join("");
                                let state=tr(match row.state{
                                    BlackChpokOperationState::Pending=>"blackchpok_queue_operation_pending",
                                    BlackChpokOperationState::ConfirmedEffect=>"blackchpok_queue_operation_effect",
                                    BlackChpokOperationState::ConfirmedNoEffect=>"blackchpok_queue_operation_no_effect",
                                    BlackChpokOperationState::Uncertain=>"blackchpok_queue_operation_uncertain",
                                });
                                ui.add(egui::Label::new(format!("{id} · {state}")).selectable(true));
                                if ui.add_enabled(row.evidence_sha256.is_some()&&request.is_none(),egui::Button::new(tr("blackchpok_queue_inspect_edit"))).clicked(){
                                    request=Some((ticket.clone(),row.id));
                                }
                                if let Some(current)=inspection.as_ref().filter(|v|v.ticket==ticket&&v.id==row.id){
                                    ui.label(tr(match current.observation{
                                        Ok(BlackChpokEditObservation::Before)=>"blackchpok_queue_edit_before",
                                        Ok(BlackChpokEditObservation::After)=>"blackchpok_queue_edit_after",
                                        Ok(BlackChpokEditObservation::Diverged)=>"blackchpok_queue_edit_diverged",
                                        Ok(BlackChpokEditObservation::Unavailable)|Err(_)=>"blackchpok_queue_edit_unavailable",
                                    }));
                                }
                            });
                        }
                    });
                });
            }
            ui.separator();
        }
        if let Some(ticket)=selected_scope{
            if !self.blackchpok_select_history_scope(&ticket){self.error=true;}
        }else if let Some((ticket,want))=history_request{
            self.blackchpok_launch_queue(ui.ctx(),move|queue,history,rows|{
                let mut view=history.filter(|v|v.ticket==ticket).unwrap_or_else(||BlackChpokHistoryView{ticket:ticket.clone(),result:None,receipts:None,dependencies:None,goal:None});
                let result=match want{
                    BlackChpokHistoryRequest::Result=>queue.blackchpok_read_display_result(&ticket).map(|value|view.result=Some(value)),
                    BlackChpokHistoryRequest::Journal=>queue.blackchpok_read_display_receipts(&ticket).map(|value|view.receipts=Some(value)),
                    BlackChpokHistoryRequest::Spec=>queue.blackchpok_read_display_spec(&ticket).map(|value|{
                        view.dependencies=Some(value.dependencies);view.goal=Some(value.goal);
                    }),
                };
                // Never keep stale cached evidence after a failed read.
                let view=result.is_ok().then_some(view);
                (Some(queue),result,None,None,view,rows)
            });
        }else if let Some((ticket,id))=request{
            self.blackchpok_launch_queue(ui.ctx(),move|queue,history,rows|{
                let observation=blackchpok_inspect_task_edit(&queue,&ticket,id);
                let history=if observation.is_ok(){history.filter(|v|v.ticket==ticket)}else{None};
                (Some(queue),Ok(()),Some(BlackChpokQueueInspection{ticket,id,observation}),None,history,rows)
            });
        }
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_default_profile_and_history_scope_survive_reopen(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_default_profile_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let workspace=root.0.join("workspace");fs::create_dir(&workspace).unwrap();
        let parent=root.0.join("config").join("BlackChpokIDE").join("RUST");
        let mut panel=BlackChpokQueuePanel::default();
        panel.blackchpok_set_default_parent(Some(parent.clone()));
        assert!(!parent.exists());
        assert!(blackchpok_default_profile_parent(&root.0.join("invalid")).is_err());
        let mut queue=blackchpok_open_default_profile(&parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"previous-chat".into(),"remember me".into()).unwrap();
        assert!(blackchpok_open_default_profile(&parent).is_err());
        drop(queue);
        let queue=blackchpok_open_default_profile(&parent).unwrap();
        let rows=queue.blackchpok_display_page(0).unwrap();
        let task=&rows[0].task;
        let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),
            workspace:task.spec.workspace.clone(),attempt:task.attempt};
        panel.queue=Some(queue);panel.display_rows=Some(rows);
        let mut wrong=ticket.clone();wrong.chat_id="foreign".into();
        assert!(!panel.blackchpok_select_history_scope(&wrong));
        panel.goal="unsaved draft".into();
        assert!(!panel.blackchpok_select_history_scope(&ticket));
        assert_eq!(panel.goal,"unsaved draft");panel.goal.clear();
        assert!(panel.blackchpok_select_history_scope(&ticket));
        assert_eq!(panel.chat,"previous-chat");
        assert_eq!(Path::new(&panel.workspace),workspace.as_path());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        assert!(panel.agent_worker.is_none()&&panel.prepared_agent.is_none());
        let retained=std::sync::Arc::new(BlackChpokWorkspaceTools::blackchpok_new(&workspace).unwrap());
        assert!(panel.blackchpok_select_editor_scope(retained.clone()));
        panel.goal="next goal".into();
        assert!(!panel.blackchpok_select_editor_scope(retained.clone()));
        let ctx=egui::Context::default();
        let original=root.0.join("original_workspace");
        fs::rename(&workspace,&original).unwrap();fs::create_dir(&workspace).unwrap();
        assert!(panel.blackchpok_submit_draft(&ctx));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while panel.worker.is_some(){
            panel.blackchpok_poll();
            assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(panel.goal_notice,Some(false));assert_eq!(panel.goal,"next goal");
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        fs::remove_dir(&workspace).unwrap();fs::rename(&original,&workspace).unwrap();
        assert!(panel.blackchpok_submit_draft(&ctx));
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while panel.worker.is_some(){
            panel.blackchpok_poll();
            assert!(std::time::Instant::now()<deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(panel.goal_notice,Some(true));assert!(panel.goal.is_empty());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),2);
        drop(panel);
        assert_eq!(blackchpok_open_default_profile(&parent).unwrap().blackchpok_task_count(),2);
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_default_profile_refuses_linked_product_directory(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_default_link_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let foreign=root.0.join("foreign");fs::create_dir(&foreign).unwrap();
        std::os::unix::fs::symlink(&foreign,root.0.join("BlackChpokIDE")).unwrap();
        assert!(blackchpok_open_default_profile(&root.0.join("BlackChpokIDE/RUST")).is_err());
        assert!(fs::read_dir(&foreign).unwrap().next().is_none());
    }
    #[test]
    fn blackchpok_io_handoff_keeps_queue_on_spawn_or_transfer_failure(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_io_handoff_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let mut queue=blackchpok_open_profile(&parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"retain".into()).unwrap();
        let mut slot=Some(queue);let ctx=egui::Context::default();
        let deny=|_:BlackChpokNativeQueue|->BlackChpokQueueReply{panic!("failed handoff executed")};
        assert!(blackchpok_spawn_io(&mut slot,&ctx,deny,|_|Err(io::ErrorKind::Other.into())).is_err());
        assert_eq!(slot.as_ref().unwrap().blackchpok_task_count(),1);
        assert!(blackchpok_open_profile(&parent).is_err());
        assert!(blackchpok_spawn_io(&mut slot,&ctx,deny,|job|{drop(job);Ok(())}).is_err());
        assert_eq!(slot.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
        assert!(blackchpok_open_profile(&parent).is_err());
        let rx=blackchpok_spawn_io(&mut slot,&ctx,|queue|{
            (Some(queue),Ok(()),None,None,None,None)
        },blackchpok_spawn_queue_io).unwrap();
        assert!(slot.is_none());
        let (queue,result,_,_,_,_)=rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        result.unwrap();let queue=queue.unwrap();
        assert_eq!(queue.blackchpok_task_count(),1);
        assert!(blackchpok_open_profile(&parent).is_err());
        drop(queue);
        assert_eq!(blackchpok_open_profile(&parent).unwrap().blackchpok_task_count(),1);
    }
    #[test]
    fn blackchpok_panel_background_agent_review_stop_and_lease(){
        use crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_model;
        use std::{sync::atomic::{AtomicUsize,Ordering},sync::Arc,time::{Duration,Instant}};
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_agent_worker_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("sample.rs"),b"unchanged").unwrap();
        let mut panel=BlackChpokQueuePanel::default();
        panel.queue=Some(blackchpok_open_profile(&parent).unwrap());
        let count=Arc::new(AtomicUsize::new(0));
        let wait=|panel:&mut BlackChpokQueuePanel,review:bool|{
            let deadline=Instant::now()+Duration::from_secs(15);
            loop{
                panel.blackchpok_poll_agent();
                if if review{panel.agent_worker.as_ref().is_some_and(|w|w.blackchpok_review().is_some())}
                    else{panel.agent_worker.is_none()}{break;}
                assert!(Instant::now()<deadline,"background agent timeout");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // Wrong/empty chat never loads a model or reserves a task.
        let calls=count.clone();
        panel.blackchpok_start_readonly_agent(workspace.clone(),"chat".into(),move |_|{
            calls.fetch_add(1,Ordering::SeqCst);Ok(blackchpok_fixture_model(r#"{"action":"final","text":"approved"}"#))
        }).unwrap();
        wait(&mut panel,false);
        assert_eq!(panel.agent_status,Some(BlackChpokWorkerStatus::NoTask));
        assert_eq!(count.load(Ordering::SeqCst),0);
        for scenario in 0..2{
            blackchpok_enqueue_goal(panel.queue.as_mut().unwrap(),&workspace,"chat".into(),"inspect".into()).unwrap();
            let calls=count.clone();
            panel.blackchpok_start_readonly_agent(workspace.clone(),"chat".into(),move |_|{
                calls.fetch_add(1,Ordering::SeqCst);
                Ok(blackchpok_fixture_model(r#"{"action":"final","text":"approved"}"#))
            }).unwrap();
            assert!(panel.queue.is_none());
            assert!(!panel.agent_worker.as_mut().unwrap().blackchpok_accept());
            assert!(blackchpok_open_profile(&parent).is_err());
            if scenario<2{
                wait(&mut panel,true);
                let worker=panel.agent_worker.as_mut().unwrap();
                assert_eq!(worker.blackchpok_review(),Some("approved"));
                if scenario==0{
                    assert!(worker.blackchpok_accept());
                    assert!(!worker.blackchpok_accept());
                }else{
                    panel.blackchpok_begin_shutdown();
                    assert!(panel.blackchpok_shutdown_busy());
                    assert!(!panel.agent_worker.as_mut().unwrap().blackchpok_accept());
                }
            }
            wait(&mut panel,false);
            assert!(!panel.blackchpok_shutdown_busy());
            let queue=panel.queue.as_ref().unwrap();
            assert!(blackchpok_open_profile(&parent).is_err());
            assert_eq!(queue.blackchpok_tasks()[0].result,"approved");
            assert_eq!(fs::read(workspace.join("sample.rs")).unwrap(),b"unchanged");
            if scenario==0{
                assert_eq!(panel.agent_status,Some(BlackChpokWorkerStatus::Accepted));
                assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
            }else{
                assert_eq!(queue.blackchpok_tasks()[1].status,BlackChpokTaskStatus::Paused);
                assert!(queue.blackchpok_tasks()[1].recovery_required);
                assert!(panel.agent_resume.is_none());
                assert!(queue.blackchpok_tasks()[1].result.is_empty());
                assert_eq!(panel.agent_status,Some(BlackChpokWorkerStatus::Stopped));
                // Stop fences further dispatch; do not clear the fence
                // merely to reach a synthetic failure scenario.
                assert!(panel.blackchpok_start_readonly_agent(workspace.clone(),"chat".into(),move |_|{
                    Ok(blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
                }).is_err());
                break;
            }
        }
        assert_eq!(count.load(Ordering::SeqCst),2);
        drop(panel);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].result,"approved");
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        drop(queue);
        // Invalid workspace preflight does not lose the existing writer,
        // load a model or reserve the pending task.
        let invalid_parent=root.0.join("invalid_profile");fs::create_dir(&invalid_parent).unwrap();
        let mut invalid=BlackChpokQueuePanel::default();
        let mut queue=blackchpok_open_profile(&invalid_parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"pending".into()).unwrap();
        invalid.queue=Some(queue);
        let calls=count.clone();
        invalid.blackchpok_start_continuous_agent(invalid_parent.clone(),"chat".into(),move |_|{
            calls.fetch_add(1,Ordering::SeqCst);Ok(blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
        }).unwrap();
        wait(&mut invalid,false);
        assert!(invalid.error);
        assert_eq!(invalid.queue.as_ref().unwrap().blackchpok_tasks()[0].status,BlackChpokTaskStatus::Pending);
        assert_eq!(invalid.queue.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
        assert!(blackchpok_open_profile(&invalid_parent).is_err());
        assert_eq!(count.load(Ordering::SeqCst),2);
        // A compiler admitted for a different workspace must not consume
        // a queued task, start inference or lose the writer.
        struct BlackChpokForeignCompiler(String);
        impl crate::blackchpok_verification_compiler::BlackChpokCompilerBackend for BlackChpokForeignCompiler{
            fn blackchpok_profile(&self)->&str{&self.0}
            fn blackchpok_check_workspace(&self,_:&Path)->Result<(),crate::blackchpok_verification_compiler::BlackChpokCompilerError>{
                Err(crate::blackchpok_verification_compiler::BlackChpokCompilerError::Approval)
            }
            fn blackchpok_check_metadata(&mut self,_:&str,_:&std::sync::atomic::AtomicBool)->Result<Vec<u8>,crate::blackchpok_verification_compiler::BlackChpokCompilerError>{
                panic!("foreign compiler executed")
            }
        }
        let profile=format!("sha256:{}","a".repeat(64));
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile.clone(),BlackChpokForeignCompiler(profile)).unwrap();
        let calls=count.clone();
        invalid.blackchpok_start_guardian_agent(workspace.clone(),"chat".into(),move |_|{
            calls.fetch_add(1,Ordering::SeqCst);Ok(blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
        },compiler).unwrap();
        wait(&mut invalid,false);
        assert!(invalid.error);
        let task=&invalid.queue.as_ref().unwrap().blackchpok_tasks()[0];
        assert_eq!(task.status,BlackChpokTaskStatus::Pending);assert_eq!(task.attempt,0);
        assert!(blackchpok_open_profile(&invalid_parent).is_err());
        assert_eq!(count.load(Ordering::SeqCst),2);
        let failure_parent=root.0.join("failure_profile");fs::create_dir(&failure_parent).unwrap();
        let mut panel=BlackChpokQueuePanel::default();
        let mut queue=blackchpok_open_profile(&failure_parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"unavailable model".into()).unwrap();
        panel.queue=Some(queue);
        // Type inference uses a real native adapter for the unreachable
        // success branch; this deliberately failed factory loads nothing.
        panel.blackchpok_start_readonly_agent(workspace.clone(),"chat".into(),move |_|{
            let result=Err(BlackChpokModelError::Unavailable);
            result.map(|_:()|blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
        }).unwrap();
        wait(&mut panel,false);
        assert!(panel.error);
        let task=&panel.queue.as_ref().unwrap().blackchpok_tasks()[0];
        assert_eq!(task.status,BlackChpokTaskStatus::Pending);
        assert_eq!(task.attempt,0);assert!(!task.recovery_required);
        assert!(blackchpok_open_profile(&failure_parent).is_err());
        // Cancellation during actual preparation has the same no-ticket
        // guarantee; cancellation after reservation remains fenced above.
        panel.blackchpok_start_continuous_agent(workspace.clone(),"chat".into(),move |stop|{
            let deadline=Instant::now()+Duration::from_secs(15);
            while !stop.load(Ordering::Acquire){
                assert!(Instant::now()<deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            Err::<(),_>(BlackChpokModelError::Cancelled)
                .map(|_|blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
        }).unwrap();
        let deadline=Instant::now()+Duration::from_secs(15);
        loop{
            panel.blackchpok_poll_agent();
            if panel.agent_worker.as_ref().and_then(|w|w.blackchpok_metrics()).is_some_and(|m|m.model_loading){break;}
            assert!(Instant::now()<deadline,"model preparation timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        wait(&mut panel,false);
        assert_eq!(panel.agent_status,Some(BlackChpokWorkerStatus::Stopped));
        assert!(panel.agent_resume.is_some());
        let task=&panel.queue.as_ref().unwrap().blackchpok_tasks()[0];
        assert_eq!(task.status,BlackChpokTaskStatus::Pending);
        assert_eq!(task.attempt,0);assert!(!task.recovery_required);
        panel.blackchpok_start_continuous_agent(workspace.clone(),"chat".into(),move |_|{
            Err::<(),_>(BlackChpokModelError::Unavailable)
                .map(|_|blackchpok_fixture_model(r#"{"action":"final","text":"wrong"}"#))
        }).unwrap();
        wait(&mut panel,false);
        assert!(panel.error&&panel.agent_resume.is_some());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
        panel.blackchpok_start_continuous_agent(workspace.clone(),"chat".into(),move |_|{
            Ok(blackchpok_fixture_model(r#"{"action":"final","text":"fresh admission"}"#))
        }).unwrap();
        wait(&mut panel,true);
        assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some("fresh admission"));
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        let deadline=Instant::now()+Duration::from_secs(15);
        loop{
            panel.blackchpok_poll_agent();
            if panel.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()){break;}
            assert!(Instant::now()<deadline,"model resume timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        wait(&mut panel,false);
        assert!(panel.agent_resume.is_some());
        drop(panel);
        let queue=blackchpok_open_profile(&failure_parent).unwrap();
        assert_eq!(queue.blackchpok_task_count(),1);
        assert_eq!(queue.blackchpok_tasks()[0].result,"fresh admission");
        assert!(!queue.blackchpok_tasks()[0].recovery_required);
    }
    #[test]
    fn blackchpok_guardian_worker_requires_distinct_edit_and_result_approvals(){
        use crate::{blackchpok_native_model::blackchpok_tests::blackchpok_fixture_sequence,
            blackchpok_verification_compiler::BlackChpokTestCompiler};
        use std::time::{Duration,Instant};
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_guardian_worker_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let workspace=workspace.canonicalize().unwrap();
        let path=workspace.join("sample.rs");
        fs::write(&path,b"pub fn f()->u32{1}").unwrap();
        let mut panel=BlackChpokQueuePanel::default();
        let mut queue=blackchpok_open_profile(&parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"repair sample".into()).unwrap();
        panel.queue=Some(queue);
        let profile=format!("sha256:{}","a".repeat(64));
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile.clone(),BlackChpokTestCompiler{
            profile,failed:false,calls:0,uncertain:false}).unwrap();
        let research_calls=std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let research=crate::blackchpok_public_research::BlackChpokPublicResearch::blackchpok_fixture(research_calls.clone());
        let identity=BlackChpokV5SessionIdentity{bundle_digest:[1;32],model_digest:[2;32],context:2048,allow_embeddings:false};
        panel.blackchpok_start_guardian_identified(workspace.clone(),"chat".into(),move |_|{
            Ok(blackchpok_fixture_sequence(&[
                r#"{"action":"read","path":"sample.rs"}"#,
                r#"{"action":"edit_exact","path":"sample.rs","old":"{1}","new":"{9}","replace_all":false}"#,
                r#"{"action":"read","path":"sample.rs"}"#,
                r#"{"action":"edit_exact","path":"sample.rs","old":"{1}","new":"{2}","replace_all":false}"#,
                r#"{"action":"final","text":"finished"}"#,
            ]))
        },compiler,Some(research),identity).unwrap();
        fn blackchpok_wait(panel:&mut BlackChpokQueuePanel,condition:impl Fn(&BlackChpokQueuePanel)->bool){
            let deadline=Instant::now()+Duration::from_secs(15);
            loop{
                panel.blackchpok_poll_agent();
                if condition(panel){return;}
                assert!(Instant::now()<deadline,"Guardian worker timeout");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let review=|p:&BlackChpokQueuePanel|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_review().is_some());
        blackchpok_wait(&mut panel,review);
        let worker=panel.agent_worker.as_mut().unwrap();
        assert!(worker.blackchpok_review_is_edit());
        assert_eq!(research_calls.load(std::sync::atomic::Ordering::Relaxed),1);
        assert!(worker.blackchpok_review().unwrap().contains("{9}"));
        assert_eq!(fs::read(&path).unwrap(),b"pub fn f()->u32{1}");
        assert!(worker.blackchpok_reject_edit());
        assert!(!worker.blackchpok_accept());
        assert!(!worker.blackchpok_reject_edit());
        blackchpok_wait(&mut panel,review);
        let worker=panel.agent_worker.as_mut().unwrap();
        assert!(worker.blackchpok_review_is_edit());
        let text=worker.blackchpok_review().unwrap();
        assert!(text.contains("Compiler receipt: verified")&&text.contains("{1}")&&text.contains("{2}"));
        assert_eq!(fs::read(&path).unwrap(),b"pub fn f()->u32{1}");
        assert!(worker.blackchpok_accept());
        assert!(!worker.blackchpok_accept());
        blackchpok_wait(&mut panel,review);
        let worker=panel.agent_worker.as_mut().unwrap();
        assert!(!worker.blackchpok_review_is_edit());
        assert_eq!(worker.blackchpok_review(),Some("finished"));
        assert!(!worker.blackchpok_reject_edit());
        assert_eq!(fs::read(&path).unwrap(),b"pub fn f()->u32{2}");
        assert!(worker.blackchpok_accept());
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        let queue=panel.queue.as_ref().unwrap();
        let task=&queue.blackchpok_tasks()[0];
        assert_eq!(task.status,BlackChpokTaskStatus::Done);
        let receipts=task.blackchpok_receipts().unwrap();
        assert_eq!(receipts.len(),1);
        assert_eq!(receipts[0].state,BlackChpokOperationState::ConfirmedEffect);
        assert!(receipts[0].evidence_sha256.is_some());
        let scope=panel.agent_resume.as_ref().expect("clean Guardian Stop retains scope");
        let profile=format!("sha256:{}","a".repeat(64));
        assert!(scope.blackchpok_check_compiler_profile(Some(&profile)));
        assert!(!scope.blackchpok_check_compiler_profile(None));
        assert_eq!(scope.blackchpok_model_identity(),Some(identity));
        let scope=panel.agent_resume.clone().unwrap();
        assert!(blackchpok_enqueue_scoped_goal(panel.queue.as_mut().unwrap(),&workspace,"other".into(),"foreign chat".into(),Some(&scope)).is_err());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        blackchpok_enqueue_scoped_goal(panel.queue.as_mut().unwrap(),&workspace,"chat".into(),"resume guardian".into(),Some(&scope)).unwrap();
        let changed=format!("sha256:{}","b".repeat(64));
        let foreign=BlackChpokWorkerCompiler::blackchpok_new(changed.clone(),BlackChpokTestCompiler{
            profile:changed,failed:false,calls:0,uncertain:false}).unwrap();
        let loads=std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls=loads.clone();
        panel.blackchpok_start_guardian_identified(workspace.clone(),"chat".into(),move |_|{
            calls.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"wrong profile"}"#]))
        },foreign,None,identity).unwrap();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        assert!(panel.error&&panel.agent_resume.is_some());
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst),0);
        let pending=&panel.queue.as_ref().unwrap().blackchpok_tasks()[1];
        assert_eq!(pending.status,BlackChpokTaskStatus::Pending);
        assert_eq!(pending.attempt,0);
        assert!(blackchpok_open_profile(&parent).is_err());
        for mismatched in [None,
            Some(BlackChpokV5SessionIdentity{model_digest:[3;32],..identity}),
            Some(BlackChpokV5SessionIdentity{bundle_digest:[3;32],..identity}),
            Some(BlackChpokV5SessionIdentity{context:4096,..identity}),
            Some(BlackChpokV5SessionIdentity{allow_embeddings:true,..identity})]{
            let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile.clone(),BlackChpokTestCompiler{
                profile:profile.clone(),failed:false,calls:0,uncertain:false}).unwrap();
            let calls=loads.clone();
            panel.blackchpok_resume_guardian_agent(move |_|{
                calls.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
                Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"wrong model"}"#]))
            },compiler,None,mismatched).unwrap();
            blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
            assert!(panel.error);
            assert_eq!(panel.agent_resume.as_ref().unwrap().blackchpok_model_identity(),Some(identity));
            assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst),0);
            assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[1].attempt,0);
            assert!(blackchpok_open_profile(&parent).is_err());
        }
        let compiler=BlackChpokWorkerCompiler::blackchpok_new(profile.clone(),BlackChpokTestCompiler{
            profile,failed:false,calls:0,uncertain:false}).unwrap();
        let wrong=format!("sha256:{}","b".repeat(64));
        let foreign=BlackChpokWorkerCompiler::blackchpok_new(wrong.clone(),BlackChpokTestCompiler{
            profile:wrong,failed:false,calls:0,uncertain:false}).unwrap();
        let calls=loads.clone();
        assert!(panel.blackchpok_stage_resume(identity,move |_|{
            calls.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"wrong staged compiler"}"#]))
        },Some(foreign),None).is_err());
        assert!(!panel.blackchpok_has_prepared_agent());
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst),0);
        panel.blackchpok_stage_resume(identity,move |_|{
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"resumed guardian"}"#]))
        },Some(compiler),None).unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[1].attempt,0);
        panel.blackchpok_start_prepared_agent().unwrap();
        blackchpok_wait(&mut panel,review);
        assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some("resumed guardian"));
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        assert!(panel.agent_resume.is_some());
        drop(panel);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].result,"finished");
        assert_eq!(queue.blackchpok_tasks()[1].result,"resumed guardian");
        assert_eq!(fs::read(&path).unwrap(),b"pub fn f()->u32{2}");
    }
    #[test]
    fn blackchpok_agent_limit_feedback_distinguishes_budget_and_context(){
        use crate::blackchpok_agent::BlackChpokAgentError as E;
        let mut panel=BlackChpokQueuePanel::default();
        for (error,key) in [(E::StepLimit,Some("blackchpok_queue_step_limit")),
            (E::EditLimit,Some("blackchpok_queue_edit_limit")),
            (E::ContextFull,Some("blackchpok_queue_context_limit")),(E::Storage,None)]{
            panel.blackchpok_accept_agent_exit(crate::blackchpok_agent_worker::BlackChpokWorkerExit{
                queue:None,resume:None,result:Err(error)});
            assert_eq!(panel.error,key.is_none());
            assert_eq!(panel.agent_limit,key);
        }
    }
    #[test]
    fn blackchpok_retained_draft_requires_explicit_resolution_before_fresh_start(){
        assert!(!blackchpok_draft_allows_start("unacknowledged",false));
        assert!(blackchpok_draft_allows_start("unacknowledged",true));
        assert!(blackchpok_draft_allows_start("",false));
        assert!(blackchpok_draft_allows_start("  ",false));
        assert_eq!(blackchpok_worker_status_key(BlackChpokWorkerStatus::Accepted),"blackchpok_queue_agent_accepted");
        assert_eq!(blackchpok_worker_status_key(BlackChpokWorkerStatus::Stopped),"blackchpok_queue_agent_stopped");
        assert_eq!(blackchpok_worker_status_key(BlackChpokWorkerStatus::NoTask),"blackchpok_queue_agent_no_task");
        assert_eq!(blackchpok_worker_status_key(BlackChpokWorkerStatus::ResourceReleased),"blackchpok_queue_agent_resource_released");
    }
    #[test]
    fn blackchpok_prepared_start_submits_first_goal_once_and_preserves_failed_draft(){
        use crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_sequence;
        use std::{sync::{Arc,atomic::{AtomicUsize,Ordering}},time::{Duration,Instant}};
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_prepared_goal_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let workspace=workspace.canonicalize().unwrap();
        let mut panel=BlackChpokQueuePanel::blackchpok_from_owned_queue(blackchpok_open_profile(&parent).unwrap());
        let identity=BlackChpokV5SessionIdentity{bundle_digest:[1;32],model_digest:[2;32],context:2048,allow_embeddings:false};
        let count=Arc::new(AtomicUsize::new(0));
        let calls=count.clone();
        panel.blackchpok_stage_agent(workspace.clone(),"chat".into(),identity,move |_|{
            calls.fetch_add(1,Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"first result"}"#]))
        },None,None).unwrap();
        panel.goal="first goal".into();
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),0);
        assert!(panel.blackchpok_start_prepared_after_inspection(true).is_err());
        assert_eq!(panel.goal,"first goal");
        assert_eq!(count.load(Ordering::SeqCst),0);
        panel.blackchpok_start_prepared_after_inspection(false).unwrap();
        assert!(panel.goal.is_empty());
        let deadline=Instant::now()+Duration::from_secs(15);
        loop{
            panel.blackchpok_poll_agent();
            if panel.agent_worker.as_ref().is_some_and(|w|w.blackchpok_review().is_some()){break;}
            assert!(Instant::now()<deadline,"first goal did not reach review");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(panel.agent_goal.is_empty());
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        assert_eq!(count.load(Ordering::SeqCst),1);
        loop{
            panel.blackchpok_poll_agent();
            if panel.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()){break;}
            assert!(Instant::now()<deadline,"first goal did not settle");
            std::thread::sleep(Duration::from_millis(5));
        }
        panel.blackchpok_begin_shutdown();
        while panel.blackchpok_shutdown_busy(){
            panel.blackchpok_poll_agent();
            assert!(Instant::now()<deadline,"worker did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[0].spec.goal,"first goal");
        let calls=count.clone();
        panel.blackchpok_stage_agent(workspace.clone(),"chat".into(),identity,move |_|{
            calls.fetch_add(1,Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"not called"}"#]))
        },None,None).unwrap();
        panel.goal="preserved draft".into();
        panel.blackchpok_discard_prepared_agent();
        assert_eq!(panel.goal,"preserved draft");
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        assert_eq!(count.load(Ordering::SeqCst),1);
    }
    #[test]
    fn blackchpok_continuous_agent_retains_model_and_prioritizes_hot_goals(){
        use crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_sequence;
        use std::{sync::{Arc,atomic::{AtomicUsize,Ordering}},time::{Duration,Instant}};
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_continuous_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let workspace=workspace.canonicalize().unwrap();
        let mut panel=BlackChpokQueuePanel::default();
        let mut queue=blackchpok_open_profile(&parent).unwrap();
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"initial".into()).unwrap();
        panel.queue=Some(queue);
        let count=Arc::new(AtomicUsize::new(0));let calls=count.clone();
        let identity=BlackChpokV5SessionIdentity{bundle_digest:[1;32],model_digest:[2;32],context:2048,allow_embeddings:false};
        // Discard a prepared grant without loading its model.
        let discarded=count.clone();
        panel.blackchpok_stage_agent(workspace.clone(),"chat".into(),identity,move |_|{
            discarded.fetch_add(1,Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"discarded"}"#]))
        },None,None).unwrap();
        panel.blackchpok_discard_prepared_agent();
        assert_eq!(count.load(Ordering::SeqCst),0);
        #[cfg(any(unix,windows))]{
            let replaced=count.clone();
            panel.blackchpok_stage_agent(workspace.clone(),"chat".into(),identity,move |_|{
                replaced.fetch_add(1,Ordering::SeqCst);
                Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"wrong root"}"#]))
            },None,None).unwrap();
            let original=root.0.join("original_workspace");
            fs::rename(&workspace,&original).unwrap();
            fs::create_dir(&workspace).unwrap();
            assert!(panel.blackchpok_start_prepared_agent().is_err());
            assert_eq!(count.load(Ordering::SeqCst),0);
            assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
            fs::remove_dir(&workspace).unwrap();
            fs::rename(original,&workspace).unwrap();
        }
        panel.blackchpok_stage_agent(workspace.clone(),"chat".into(),identity,move |_|{
            calls.fetch_add(1,Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[
                r#"{"action":"plan","text":"initial result","goals":["planned"]}"#,
                r#"{"action":"final","text":"priority result"}"#,
                r#"{"action":"final","text":"planned result"}"#,
                r#"{"action":"final","text":"idle wake result"}"#,
            ]))
        },None,None).unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert!(panel.agent_worker.is_none());
        assert_eq!(count.load(Ordering::SeqCst),0);
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[0].attempt,0);
        assert!(panel.blackchpok_model_controls_reserved());
        assert_eq!(panel.blackchpok_start_prepared_after_inspection(true).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        assert!(panel.blackchpok_has_prepared_agent());
        assert_eq!(count.load(Ordering::SeqCst),0);
        assert!(panel.blackchpok_start_prepared_after_inspection(false).is_ok());
        assert!(panel.blackchpok_model_controls_reserved());
        assert!(!panel.blackchpok_has_prepared_agent());
        assert!(panel.blackchpok_start_prepared_agent().is_err());
        fn blackchpok_wait(panel:&mut BlackChpokQueuePanel,condition:impl Fn(&BlackChpokQueuePanel)->bool){
            let deadline=Instant::now()+Duration::from_secs(15);
            loop{
                panel.blackchpok_poll_agent();
                if condition(panel){return;}
                assert!(Instant::now()<deadline,"continuous agent timeout");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let review=|panel:&BlackChpokQueuePanel|panel.agent_worker.as_ref().is_some_and(|w|w.blackchpok_review().is_some());
        blackchpok_wait(&mut panel,review);
        let plan=panel.agent_worker.as_ref().unwrap().blackchpok_review().unwrap().to_owned();
        assert!(plan.contains("initial result")&&plan.contains("1. \"planned\""));
        panel.agent_goal="urgent user goal".into();
        let worker=panel.agent_worker.as_mut().unwrap();
        assert!(worker.blackchpok_submit_goal(&panel.agent_goal));
        assert!(!worker.blackchpok_submit_goal("duplicate"));
        blackchpok_wait(&mut panel,|p|p.agent_goal_notice==Some(true));
        assert!(panel.agent_goal.is_empty());
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        assert!(!panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        for expected in ["priority result","planned result"]{
            blackchpok_wait(&mut panel,review);
            assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some(expected));
            assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        }
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        assert_eq!(count.load(Ordering::SeqCst),1);
        assert!(blackchpok_open_profile(&parent).is_err());
        panel.agent_goal_notice=None;panel.agent_goal="wake from idle".into();
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_submit_goal(&panel.agent_goal));
        blackchpok_wait(&mut panel,review);
        assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some("idle wake result"));
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        assert_eq!(count.load(Ordering::SeqCst),1);
        let stats=panel.agent_worker.as_ref().unwrap().blackchpok_metrics().unwrap();
        assert_eq!(stats.model_loads,1);
        assert!(stats.model_resident&&!stats.model_loading);
        assert_eq!(stats.accepted_tasks,4);
        let native=stats.model.unwrap();
        assert_eq!(native.completions,4);
        assert!(native.prompt_tokens>0&&native.generated_tokens>0);
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        assert_eq!(panel.agent_status,Some(BlackChpokWorkerStatus::Stopped));
        let queue=panel.queue.as_ref().unwrap();
        assert_eq!(queue.blackchpok_task_count(),4);
        assert_eq!(queue.blackchpok_tasks()[0].result,plan);
        assert_eq!(queue.blackchpok_tasks()[1].result,"priority result");
        assert_eq!(queue.blackchpok_tasks()[2].result,"planned result");
        assert_eq!(queue.blackchpok_tasks()[3].result,"idle wake result");
        assert!(queue.blackchpok_tasks().iter().all(|t|t.status==BlackChpokTaskStatus::Done&&!t.recovery_required));
        assert!(blackchpok_open_profile(&parent).is_err());
        assert!(panel.agent_resume.is_some());
        assert_eq!(panel.chat,"chat");
        assert_eq!(Path::new(&panel.workspace),workspace.as_path());
        // The new factory is independently supplied by the host, not
        // recovered from the old model or from the continuation scope.
        assert_eq!(panel.agent_resume.as_ref().unwrap().blackchpok_model_identity(),Some(identity));
        blackchpok_enqueue_goal(panel.queue.as_mut().unwrap(),&workspace,"chat".into(),"restart goal".into()).unwrap();
        for mismatched in [
            BlackChpokV5SessionIdentity{bundle_digest:[3;32],..identity},
            BlackChpokV5SessionIdentity{model_digest:[3;32],..identity},
            BlackChpokV5SessionIdentity{context:4096,..identity},
            BlackChpokV5SessionIdentity{allow_embeddings:true,..identity}]{
            let calls=count.clone();
            assert!(panel.blackchpok_resume_readonly_agent(move |_|{
                calls.fetch_add(1,Ordering::SeqCst);
                Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"wrong model"}"#]))
            },mismatched).is_err());
            assert!(panel.agent_worker.is_none());
            assert_eq!(count.load(Ordering::SeqCst),1);
            assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[4].attempt,0);
            assert_eq!(panel.agent_resume.as_ref().unwrap().blackchpok_model_identity(),Some(identity));
        }
        let calls=count.clone();
        panel.blackchpok_stage_resume(identity,move |_|{
            calls.fetch_add(1,Ordering::SeqCst);
            Ok(blackchpok_fixture_sequence(&[r#"{"action":"final","text":"restart result"}"#]))
        },None,None).unwrap();
        assert!(panel.blackchpok_has_prepared_agent());
        assert_eq!(count.load(Ordering::SeqCst),1);
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_tasks()[4].attempt,0);
        panel.blackchpok_start_prepared_agent().unwrap();
        blackchpok_wait(&mut panel,review);
        assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some("restart result"));
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        assert_eq!(count.load(Ordering::SeqCst),2);
        let stats=panel.agent_worker.as_ref().unwrap().blackchpok_metrics().unwrap();
        assert_eq!((stats.model_loads,stats.accepted_tasks),(1,1));
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        assert!(panel.agent_resume.is_some());
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),5);
        drop(panel);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_task_count(),5);
        assert_eq!(queue.blackchpok_tasks()[4].result,"restart result");
        assert_eq!(queue.blackchpok_tasks()[1].result,"priority result");
        assert_eq!(queue.blackchpok_tasks()[2].result,"planned result");
        for task in queue.blackchpok_tasks(){
            let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),
                workspace:task.spec.workspace.clone(),attempt:task.attempt};
            queue.blackchpok_check_history(&ticket).unwrap();
            assert!(queue.blackchpok_evidence_root().join(format!("blackchpok_history_{:016x}.v1",task.attempt)).is_file());
        }
        assert!(fs::read_dir(&workspace).unwrap().next().is_none());
    }
    #[test]
    fn blackchpok_hot_goal_during_model_preparation_precedes_planned_work(){
        use crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_sequence;
        use std::time::{Duration,Instant};
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_load_goal_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let workspace=workspace.canonicalize().unwrap();
        let mut queue=blackchpok_open_profile(&parent).unwrap();
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"planned".into(),chat_id:"chat".into(),
            workspace:workspace.to_str().unwrap().into(),goal:"planned work".into(),from_user:false,
            dependencies:vec![]}).unwrap();
        let mut panel=BlackChpokQueuePanel::default();panel.queue=Some(queue);
        let (loading,started)=mpsc::sync_channel(1);
        let (release,proceed)=mpsc::sync_channel(1);
        panel.blackchpok_start_continuous_agent(workspace,"chat".into(),move |_|{
            loading.send(()).map_err(|_|BlackChpokModelError::Unavailable)?;
            proceed.recv_timeout(Duration::from_secs(15)).map_err(|_|BlackChpokModelError::Unavailable)?;
            Ok(blackchpok_fixture_sequence(&[
                r#"{"action":"final","text":"user result"}"#,
                r#"{"action":"final","text":"planned result"}"#,
            ]))
        }).unwrap();
        started.recv_timeout(Duration::from_secs(15)).unwrap();
        panel.agent_goal="priority while loading".into();
        assert!(panel.agent_worker.as_mut().unwrap().blackchpok_submit_goal(&panel.agent_goal));
        release.send(()).unwrap();
        fn blackchpok_wait(panel:&mut BlackChpokQueuePanel,condition:impl Fn(&BlackChpokQueuePanel)->bool){
            let deadline=Instant::now()+Duration::from_secs(15);
            loop{
                panel.blackchpok_poll_agent();
                if condition(panel){return;}
                assert!(Instant::now()<deadline,"model preparation goal timeout");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        for expected in ["user result","planned result"]{
            blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_review().is_some()));
            assert_eq!(panel.agent_worker.as_ref().unwrap().blackchpok_review(),Some(expected));
            assert!(panel.agent_worker.as_mut().unwrap().blackchpok_accept());
        }
        blackchpok_wait(&mut panel,|p|p.agent_worker.as_ref().is_some_and(|w|w.blackchpok_idle()));
        assert!(panel.agent_goal.is_empty());
        assert_eq!(panel.agent_goal_notice,Some(true));
        panel.agent_worker.as_mut().unwrap().blackchpok_stop();
        blackchpok_wait(&mut panel,|p|p.agent_worker.is_none());
        drop(panel);
        let queue=blackchpok_open_profile(&parent).unwrap();
        let tasks=queue.blackchpok_tasks();
        assert_eq!(tasks.len(),2);
        let user=tasks.iter().find(|t|t.spec.from_user).unwrap();
        let planned=tasks.iter().find(|t|!t.spec.from_user).unwrap();
        assert_eq!(user.result,"user result");assert_eq!(planned.result,"planned result");
        assert!(user.attempt<planned.attempt);
        for task in tasks{
            assert_eq!(task.status,BlackChpokTaskStatus::Done);assert!(!task.recovery_required);
            let ticket=BlackChpokTicket{id:task.spec.id.clone(),chat_id:task.spec.chat_id.clone(),
                workspace:task.spec.workspace.clone(),attempt:task.attempt};
            queue.blackchpok_check_history(&ticket).unwrap();
        }
    }
    #[test]
    fn blackchpok_panel_draft_clears_only_after_durable_ack(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_draft_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let root=BlackChpokTemp(base);
        let parent=root.0.join("profile");let workspace=root.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let mut panel=BlackChpokQueuePanel::default();
        panel.queue=Some(blackchpok_open_profile(&parent).unwrap());
        panel.workspace=workspace.to_str().unwrap().into();panel.chat="chat".into();
        panel.goal="one durable task".into();
        let ctx=egui::Context::default();
        assert!(panel.blackchpok_submit_draft(&ctx));
        assert_eq!(panel.goal,"one durable task");
        assert!(!panel.blackchpok_submit_draft(&ctx));
        fn blackchpok_wait(panel:&mut BlackChpokQueuePanel){
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(15);
            while panel.worker.is_some(){
                panel.blackchpok_poll();
                assert!(std::time::Instant::now()<deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        blackchpok_wait(&mut panel);
        assert!(panel.goal.is_empty());assert_eq!(panel.goal_notice,Some(true));
        assert!(!panel.blackchpok_submit_draft(&ctx));
        panel.workspace=parent.to_str().unwrap().into();panel.goal="invalid scope draft".into();
        assert!(panel.blackchpok_submit_draft(&ctx));
        blackchpok_wait(&mut panel);
        assert_eq!(panel.goal,"invalid scope draft");assert_eq!(panel.goal_notice,Some(false));
        assert_eq!(panel.queue.as_ref().unwrap().blackchpok_task_count(),1);
        drop(panel);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_task_count(),1);
        assert_eq!(queue.blackchpok_tasks()[0].spec.goal,"one durable task");
    }
    #[test]
    fn blackchpok_panel_persists_task_without_dispatch(){
        let base=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_queue_panel_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let temp=BlackChpokTemp(base);
        let parent=temp.0.join("profile");let workspace=temp.0.join("workspace");
        fs::create_dir(&parent).unwrap();fs::create_dir(&workspace).unwrap();
        let mut queue=blackchpok_open_profile(&parent).unwrap();
        assert!(blackchpok_enqueue_goal(&mut queue,&parent,"chat".into(),"invalid overlap".into()).is_err());
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"inspect".into()).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Pending);
        assert_eq!(queue.blackchpok_tasks()[0].attempt,0);
        assert!(blackchpok_open_profile(&parent).is_err());
        drop(queue);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].spec.goal,"inspect");
        assert_eq!(queue.blackchpok_tasks()[0].attempt,0);
        // Continue the same real queue profile into the existing native
        // model adapter/agent. A scripted session is not physical inference.
        use crate::{blackchpok_agent::{BlackChpokAgent,BlackChpokAgentStep},
            blackchpok_native_model::blackchpok_tests::blackchpok_fixture_model,
            blackchpok_verification::BlackChpokPermissionMode};
        use std::sync::atomic::AtomicBool;
        fs::write(workspace.join("sample.rs"),b"pub fn sample() {}").unwrap();
        let mut agent=BlackChpokAgent::blackchpok_from_queue(queue,&workspace,BlackChpokPermissionMode::ReadOnly).unwrap();
        assert!(!agent.blackchpok_start_next("other-chat").unwrap());
        assert!(agent.blackchpok_start_next("chat").unwrap());
        // A dispatch attempt is a durable queue generation, not a count.
        let attempt=agent.blackchpok_tasks()[0].attempt;
        assert!(attempt>0);
        let stop=AtomicBool::new(false);
        let mut model=blackchpok_fixture_model(r#"{"action":"read","path":"sample.rs"}"#);
        assert_eq!(agent.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
        let mut model=blackchpok_fixture_model(r#"{"action":"final","text":"inspection complete"}"#);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Active);
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        // Return the same writer lease to the IDE, then independently
        // reopen to verify that the accepted result was durably published.
        let queue=agent.blackchpok_release_queue().unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert!(blackchpok_open_profile(&parent).is_err());
        drop(queue);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert_eq!(queue.blackchpok_tasks()[0].attempt,attempt);
        assert_eq!(queue.blackchpok_tasks()[0].result,"inspection complete");
        assert_eq!(fs::read(workspace.join("sample.rs")).unwrap(),b"pub fn sample() {}");
        // Same persisted profile, next task, real model adapter cancellation
        // during tokenization. Must retain the accepted earlier result, fence
        // the interrupted task and require explicit recovery after reopening.
        let mut queue=queue;
        blackchpok_enqueue_goal(&mut queue,&workspace,"chat".into(),"interrupt during preparation".into()).unwrap();
        let mut agent=BlackChpokAgent::blackchpok_from_queue(queue,&workspace,BlackChpokPermissionMode::ReadOnly).unwrap();
        assert!(agent.blackchpok_start_next("chat").unwrap());
        let mut model=crate::blackchpok_native_model::blackchpok_tests::blackchpok_fixture_cancel_preparation();
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::Stopped));
        assert!(stop.load(std::sync::atomic::Ordering::Acquire));
        assert!(agent.blackchpok_events().is_empty());
        assert!(agent.blackchpok_result_review().is_none());
        assert_eq!(agent.blackchpok_tasks()[1].status,BlackChpokTaskStatus::Paused);
        assert!(agent.blackchpok_tasks()[1].recovery_required);
        let queue=agent.blackchpok_release_queue().unwrap();
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        drop(queue);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].result,"inspection complete");
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        assert!(queue.blackchpok_tasks()[1].result.is_empty());
        assert_eq!(fs::read(workspace.join("sample.rs")).unwrap(),b"pub fn sample() {}");

        // Continue the same accepted/cancelled agent history through the
        // exact host recovery path used by the IDE. Synthetic interruption
        // only; never point the rehearsal at a real profile.
        let root=queue.blackchpok_evidence_root().to_path_buf();
        drop(queue);
        let committed=root.join("blackchpok_queue.v1");
        let staged=root.join("blackchpok_queue.v1.staged");
        let before=fs::read(&committed).unwrap();
        let partial=b"synthetic interrupted queue publication";
        fs::write(&staged,partial).unwrap();
        assert!(blackchpok_open_profile(&parent).is_err());
        let review=blackchpok_inspect_profile_stage(&parent).unwrap();
        assert_eq!(review.blackchpok_root(),root.as_path());
        assert_eq!(review.staged_generation,None);
        assert!(blackchpok_confirm_profile_stage(review,false).is_err());
        assert_eq!(fs::read(&committed).unwrap(),before);
        assert_eq!(fs::read(&staged).unwrap(),partial);
        let review=blackchpok_inspect_profile_stage(&parent).unwrap();
        fs::write(&staged,b"changed after review").unwrap();
        assert!(blackchpok_confirm_profile_stage(review,true).is_err());
        assert_eq!(fs::read(&committed).unwrap(),before);
        fs::write(&staged,partial).unwrap();
        let review=blackchpok_inspect_profile_stage(&parent).unwrap();
        let mut queue=blackchpok_confirm_profile_stage(review,true).unwrap();
        assert!(queue.blackchpok_paused());
        assert_eq!(queue.blackchpok_tasks()[0].result,"inspection complete");
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        assert!(queue.blackchpok_reserve("chat",workspace.canonicalize().unwrap().to_str().unwrap()).unwrap().is_none());
        assert!(!staged.exists());
        assert!(fs::read_dir(&root).unwrap().filter_map(Result::ok)
            .any(|entry|entry.file_name().to_string_lossy().starts_with("blackchpok_queue.blackchpok_archive.staged.")
                &&fs::read(entry.path()).is_ok_and(|bytes|bytes==partial)));
        drop(queue);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert!(queue.blackchpok_paused());
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        assert_eq!(queue.blackchpok_tasks()[0].result,"inspection complete");
        assert_eq!(fs::read(workspace.join("sample.rs")).unwrap(),b"pub fn sample() {}");
        let absent=temp.0.join("absent_profile");fs::create_dir(&absent).unwrap();
        assert!(blackchpok_inspect_profile_stage(&absent).is_err());
        assert!(!absent.join(BLACKCHPOK_PROFILE_DIR).exists());
    }
}
