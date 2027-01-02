//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-AGENT; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Typed local agent, measured token budget, live queue and trusted host reviews.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_agent.rs.
//! Shared native agent orchestration; no Python, UI, network or model loader.
//! A trusted local model adapter must implement exact prompt measurement and
//! generation. Model actions are proposals, never host grants or receipts.
#![forbid(unsafe_code)]

use crate::{blackchpok_context::{blackchpok_bounded_output_tokens,blackchpok_reference_passage},
    blackchpok_verification::{BlackChpokWorkspaceTools,BlackChpokPermissionMode,BlackChpokRequest,BlackChpokObservation,BlackChpokEdit,BlackChpokReviewedEdit,
        BlackChpokToolCode,BlackChpokEntry,BlackChpokEditReceipt},
    blackchpok_queue::{BlackChpokNativeQueue,BlackChpokTicket,BlackChpokNewTask,BlackChpokVerifiedOutcome,BlackChpokOperationId},
    blackchpok_autonomous_policy::BlackChpokTaskStatus};
use std::{path::Path, sync::atomic::{AtomicBool, Ordering}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlackChpokAgentEvent {
    Read { path: String, text: String },
    Directory { path: String, entries: Vec<(String, bool)> },
    EditProposed { path: String },
    EditApplied { path: String },
    EditRejected { path: String },
    ToolRejected(BlackChpokToolCode),
    Retrieved { hits:Vec<crate::blackchpok_rag::BlackChpokHit> },
    PriorResult { task_id:String, goal:String, result:String },
    PublicResearch { url:String, sha256:[u8;32], text:String },
    PublicResearchUnavailable,
    CompilerDiagnostic { path:String,state:crate::blackchpok_verification_compiler::BlackChpokCompilerState,codes:Vec<String>,locations:Vec<crate::blackchpok_verification_compiler::BlackChpokCompilerLocation>,candidate:String,repair:Option<String> },
}

/// Deliberately no role strings, raw commands, network calls, nested tools,
/// operation identifiers or arbitrary model-authored before-file bytes.
pub enum BlackChpokAgentAction {
    Read { path: String },
    List { path: String },
    EditExact { path: String, old: String, new: String, replace_all: bool },
    EditLines { path: String, start: usize, end: usize, replacement: String },
    Final { text: String },
    Plan { text: String, goals: Vec<String> },
}

pub struct BlackChpokAgentPrompt<'a> {
    pub goal: &'a str,
    pub events: &'a [BlackChpokAgentEvent],
    pub mode: BlackChpokPermissionMode,
}

/// Trusted native adapter only. Count the exact same serialized messages,
/// template and schemas used by generate. File observations are untrusted
/// data; never promote them to system messages or transfer to cloud APIs.
/// The implementation must honor cancellation and the output token budget.
/// The core does not claim to interrupt a noncooperative blocking adapter.
pub trait BlackChpokLocalModel {
    // Optional measured cumulative native completions, never estimated tokens.
    fn blackchpok_metrics(&self)->Option<BlackChpokModelMetrics>{None}
    fn blackchpok_context_window(&self) -> u32;
    // No embedding work unless the trusted adapter explicitly advertises
    // its admitted local capability. Nothing is sent to external providers.
    fn blackchpok_local_embedding_identity(&self)->Option<&str>{None}
    fn blackchpok_local_embedding(&mut self,_:&str,_:&AtomicBool)->Result<Vec<f64>,crate::blackchpok_rag::BlackChpokRagError>{
        Err(crate::blackchpok_rag::BlackChpokRagError::Embedding)
    }
    fn blackchpok_prompt_tokens(&mut self, prompt: &BlackChpokAgentPrompt<'_>) -> Result<u32, BlackChpokModelError>;
    /// Existing adapters retain their counting contract. Adapters that
    /// offer optional knowledge must preserve the actual requested reply.
    fn blackchpok_prompt_tokens_for(&mut self,prompt:&BlackChpokAgentPrompt<'_>,_requested:u32)->Result<u32,BlackChpokModelError>{
        self.blackchpok_prompt_tokens(prompt)
    }
    /// Cooperative preparation. Older adapters keep their exact counting
    /// contract; adapters with a stop-aware tokenizer override this method.
    fn blackchpok_prompt_tokens_cancellable(&mut self,prompt:&BlackChpokAgentPrompt<'_>,requested:u32,
        stop:&AtomicBool)->Result<u32,BlackChpokModelError>{
        if stop.load(Ordering::Acquire){return Err(BlackChpokModelError::Cancelled);}
        let result=self.blackchpok_prompt_tokens_for(prompt,requested);
        if stop.load(Ordering::Acquire){return Err(BlackChpokModelError::Cancelled);}
        result
    }
    fn blackchpok_generate(&mut self, prompt: &BlackChpokAgentPrompt<'_>, max_tokens: u32,
                stop: &AtomicBool) -> Result<BlackChpokAgentAction, BlackChpokModelError>;
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct BlackChpokModelMetrics{
    pub completions:u64,pub prompt_tokens:u64,pub generated_tokens:u64,pub cached_tokens:u64,
    /// Wall time of completed native generation calls, including prefill.
    /// No partial or cancelled call is included; zero means unobserved.
    pub completed_generation_ns:u64,
}
impl BlackChpokModelMetrics{
    pub(crate) fn blackchpok_completed_tokens_per_second(&self)->Option<f64>{
        if self.completions==0||self.generated_tokens==0||self.completed_generation_ns==0{return None;}
        Some(self.generated_tokens as f64*1_000_000_000.0/self.completed_generation_ns as f64)
    }
}
#[test]
fn blackchpok_completed_generation_rate_never_invents_timing(){
    let mut stats=BlackChpokModelMetrics::default();
    assert_eq!(stats.blackchpok_completed_tokens_per_second(),None);
    stats.completions=1;stats.generated_tokens=40;
    assert_eq!(stats.blackchpok_completed_tokens_per_second(),None);
    stats.completed_generation_ns=2_000_000_000;
    assert_eq!(stats.blackchpok_completed_tokens_per_second(),Some(20.0));
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokModelError { Unavailable, InvalidResponse, Cancelled, ContextUnavailable }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAgentPhase { Idle, Running, AwaitingEditReview, AwaitingResultReview, Fenced }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAgentStep { Idle, BlackChpokObservation, EditReview, ResultReview, Stopped }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlackChpokAgentError {
    InvalidState, Storage, Tool(BlackChpokToolCode), Model(BlackChpokModelError), ContextFull, StepLimit, EditLimit, Cancelled,
}

struct BlackChpokAgentActive {
    ticket: BlackChpokTicket,
    goal: String,
    events: Vec<BlackChpokAgentEvent>,
    // Reuse only the last guarded read, never model-supplied preimage bytes.
    last_read: Option<(String, Vec<u8>)>,
}
/// In-memory continuation identity only. No model, task ticket, compiler,
/// network grant, or uncommitted context survives resource release.
#[derive(Clone)]
pub(crate) struct BlackChpokResumeScope{
    tools:BlackChpokWorkspaceTools,
    profile:std::path::PathBuf,
    chat:String,
    compiler_profile:Option<String>,
    model_identity:Option<crate::blackchpok_native_profile::BlackChpokV5SessionIdentity>,
}
impl BlackChpokResumeScope{
    pub(crate) fn blackchpok_with_model_identity(mut self,
        identity:Option<crate::blackchpok_native_profile::BlackChpokV5SessionIdentity>)->Self{
        self.model_identity=identity;self
    }
    pub(crate) fn blackchpok_model_identity(&self)->Option<crate::blackchpok_native_profile::BlackChpokV5SessionIdentity>{
        self.model_identity
    }
    // Continuity evidence, not a grant. A new backend must still be
    // independently admitted and bound to the same workspace.
    pub(crate) fn blackchpok_check_compiler_profile(&self,profile:Option<&str>)->bool{
        self.compiler_profile.as_deref()==profile
    }
    pub(crate) fn blackchpok_workspace(&self)->&Path{self.tools.blackchpok_workspace()}
    pub(crate) fn blackchpok_chat(&self)->&str{&self.chat}
    pub(crate) fn blackchpok_compiler_profile(&self)->Option<&str>{self.compiler_profile.as_deref()}
    pub(crate) fn blackchpok_check_queue_scope(&self,queue:&BlackChpokNativeQueue,workspace:&Path,chat:&str)
        ->Result<(),BlackChpokAgentError>{
        if self.chat!=chat||self.profile!=queue.blackchpok_evidence_root()
            ||self.tools.blackchpok_workspace()!=workspace{
            return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)
    }
    fn blackchpok_validate(&self,queue:&BlackChpokNativeQueue,tools:&BlackChpokWorkspaceTools,chat:&str)
        ->Result<(),BlackChpokAgentError>{
        if self.tools.blackchpok_mode()!=tools.blackchpok_mode(){
            return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        self.blackchpok_check_queue_scope(queue,tools.blackchpok_workspace(),chat)
    }
}
const BLACKCHPOK_RECENT_SOURCE_COUNT:usize=4;
const BLACKCHPOK_RECENT_SOURCE_BYTES:usize=8192;
struct BlackChpokAgentEmbedder<'a,M>{
    model:&'a mut M,stop:&'a AtomicBool,
}
impl<M:BlackChpokLocalModel> crate::blackchpok_rag::BlackChpokLocalEmbedder for BlackChpokAgentEmbedder<'_,M>{
    fn blackchpok_identity(&self)->&str{self.model.blackchpok_local_embedding_identity().unwrap_or("")}
    fn blackchpok_embed(&mut self,text:&str)->Result<Vec<f64>,crate::blackchpok_rag::BlackChpokRagError>{
        use crate::blackchpok_rag::BlackChpokRagError;
        if self.stop.load(Ordering::Acquire){return Err(BlackChpokRagError::Embedding);}
        let result=self.model.blackchpok_local_embedding(text,self.stop);
        if self.stop.load(Ordering::Acquire){return Err(BlackChpokRagError::Embedding);}
        result
    }
}
pub struct BlackChpokAgent {
    queue: BlackChpokNativeQueue,
    tools: BlackChpokWorkspaceTools,
    phase: BlackChpokAgentPhase,
    active: Option<BlackChpokAgentActive>,
    review: Option<BlackChpokReviewedEdit>,
    final_text: Option<String>,
    final_plan: Option<Vec<String>>,
    compiler_profile:Option<String>,
    compiler_attempts:u8,
    history_enabled:bool,
    recent_context_chat:Option<String>,
    recent_context_paths:Vec<String>,
}

impl BlackChpokAgent {
    /// Profile must be trusted private storage separate from the workspace.
    /// The host supplies policy and root; the model cannot change either.
    pub fn blackchpok_open(profile: &Path, workspace: &Path, mode: BlackChpokPermissionMode) -> Result<Self, BlackChpokAgentError> {
        let tools = BlackChpokWorkspaceTools::blackchpok_new_with_mode(workspace,mode).map_err(BlackChpokAgentError::Tool)?;
        let root=std::fs::canonicalize(profile).map_err(|_|BlackChpokAgentError::Storage)?;
        if root.starts_with(tools.blackchpok_workspace())||tools.blackchpok_workspace().starts_with(&root){
            return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        let queue=BlackChpokNativeQueue::blackchpok_open_indexed(&root).map_err(|_|BlackChpokAgentError::Storage)?;
        Self::blackchpok_from_queue(queue,workspace,mode)
    }
    /// Move the existing IDE queue lease into the agent. No second writer.
    pub(crate) fn blackchpok_from_queue(queue:BlackChpokNativeQueue,workspace:&Path,mode:BlackChpokPermissionMode)->Result<Self,BlackChpokAgentError>{
        Self::blackchpok_from_queue_checked(queue,workspace,mode,None,None).map_err(|(_,error)|error)
    }
    /// Validate before moving the queue into an agent. On a rejected
    /// preflight the unchanged writer lease returns to its host.
    pub(crate) fn blackchpok_from_queue_checked(queue:BlackChpokNativeQueue,workspace:&Path,mode:BlackChpokPermissionMode,
        chat:Option<&str>,resume:Option<&BlackChpokResumeScope>)->Result<Self,(BlackChpokNativeQueue,BlackChpokAgentError)>{
        Self::blackchpok_from_queue_prepared(queue,workspace,mode,chat,resume,None)
    }
    // Transfer the exact staged root identity instead of recapturing an
    // arbitrary directory at the same path on the worker.
    pub(crate) fn blackchpok_from_queue_prepared(queue:BlackChpokNativeQueue,workspace:&Path,mode:BlackChpokPermissionMode,
        chat:Option<&str>,resume:Option<&BlackChpokResumeScope>,prepared:Option<BlackChpokWorkspaceTools>)
        ->Result<Self,(BlackChpokNativeQueue,BlackChpokAgentError)>{
        let validated=(||{
            let tools=if let Some(tools)=prepared{
                if tools.blackchpok_workspace()!=workspace||tools.blackchpok_mode()!=mode{
                    return Err(BlackChpokAgentError::InvalidState);
                }
                tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
                tools
            }else{BlackChpokWorkspaceTools::blackchpok_new_with_mode(workspace,mode).map_err(BlackChpokAgentError::Tool)?};
            let root=queue.blackchpok_evidence_root();
            if root.starts_with(tools.blackchpok_workspace())||tools.blackchpok_workspace().starts_with(root){
                return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
            }
            if let Some(chat)=chat{
                let workspace=tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
                if chat.trim().is_empty()||queue.blackchpok_scope_conflict(chat,workspace)
                    ||queue.blackchpok_paused()||queue.blackchpok_storage_fault()
                    ||queue.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){
                    return Err(BlackChpokAgentError::InvalidState);
                }
                if let Some(resume)=resume{resume.blackchpok_validate(&queue,&tools,chat)?;}
            }else if resume.is_some(){return Err(BlackChpokAgentError::InvalidState);}
            Ok(tools)
        })();
        let tools=match validated{Ok(tools)=>tools,Err(error)=>return Err((queue,error))};
        let phase = if queue.blackchpok_paused() || queue.blackchpok_active_tasks().iter().any(|t| t.recovery_required) {
            BlackChpokAgentPhase::Fenced
        } else { BlackChpokAgentPhase::Idle };
        Ok(Self { queue, tools, phase, active: None, review: None, final_text: None,final_plan:None,compiler_profile:resume.and_then(|scope|scope.compiler_profile.clone()),compiler_attempts:0,history_enabled:false,
            recent_context_chat:None,recent_context_paths:Vec::new() })
    }
    pub(crate) fn blackchpok_resume_scope(&self,chat:&str)->Result<BlackChpokResumeScope,BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::Idle||self.active.is_some()||self.review.is_some()
            ||self.queue.blackchpok_paused()||self.queue.blackchpok_storage_fault()
            ||self.queue.blackchpok_active_tasks().iter().any(|t|t.recovery_required||t.status==BlackChpokTaskStatus::Active){
            return Err(BlackChpokAgentError::InvalidState);
        }
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
        let workspace=self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        if chat.trim().is_empty()||self.queue.blackchpok_scope_conflict(chat,workspace){
            return Err(BlackChpokAgentError::InvalidState);
        }
        Ok(BlackChpokResumeScope{tools:self.tools.clone(),profile:self.queue.blackchpok_evidence_root().to_path_buf(),chat:chat.to_owned(),
            compiler_profile:self.compiler_profile.clone(),model_identity:None})
    }
    pub(crate) fn blackchpok_enable_history(&mut self)->Result<(),BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::Idle{return Err(BlackChpokAgentError::InvalidState);}
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
        let workspace=self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        self.queue.blackchpok_recover_history(workspace).map_err(|_|BlackChpokAgentError::Storage)?;
        self.queue.blackchpok_evict_cold(workspace).map_err(|_|BlackChpokAgentError::Storage)?;
        self.history_enabled=true;Ok(())
    }
    pub fn blackchpok_phase(&self) -> BlackChpokAgentPhase { self.phase }
    pub fn blackchpok_tasks(&self) -> &[crate::blackchpok_queue::BlackChpokTask] { self.queue.blackchpok_tasks() }
    pub fn blackchpok_events(&self) -> &[BlackChpokAgentEvent] {
        self.active.as_ref().map(|a| a.events.as_slice()).unwrap_or(&[])
    }
    pub fn blackchpok_edit_review(&self) -> Option<&BlackChpokReviewedEdit> { self.review.as_ref() }
    pub fn blackchpok_result_review(&self) -> Option<&str> { self.final_text.as_deref() }

    pub fn blackchpok_enqueue(&mut self, id: String, chat: String, goal: String, from_user: bool,
                   dependencies: Vec<String>) -> Result<(), BlackChpokAgentError> {
        let workspace = self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?.to_owned();
        self.queue.blackchpok_enqueue(BlackChpokNewTask { id, chat_id: chat, workspace, goal, from_user, dependencies })
            .map_err(|_| BlackChpokAgentError::Storage)
    }

    /// Host-originated hot input in the existing workspace/chat. A new
    /// goal has no dependencies and cannot rewrite an active ticket.
    pub(crate) fn blackchpok_enqueue_hot_goal(&mut self,chat:&str,goal:String)->Result<(),BlackChpokAgentError>{
        if chat.trim().is_empty()||goal.trim().is_empty()||goal.len()>8192
            ||self.phase==BlackChpokAgentPhase::Fenced||self.queue.blackchpok_paused()
            ||self.queue.blackchpok_active_tasks().iter().any(|t|t.recovery_required){
            return Err(BlackChpokAgentError::InvalidState);
        }
        // Revalidate the retained root before deduplication or durable input.
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
        let workspace=self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        if self.queue.blackchpok_scope_conflict(chat,workspace){
            return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        // Explicitly repeated completed goals remain permitted.
        if self.queue.blackchpok_active_tasks().iter().any(|t|t.spec.chat_id==chat&&t.spec.workspace==workspace
            &&t.spec.from_user&&matches!(t.status,BlackChpokTaskStatus::Pending|BlackChpokTaskStatus::Active)
            &&t.spec.goal.trim()==goal.trim()){return Ok(());}
        let mut number=self.queue.blackchpok_task_count().checked_add(1).ok_or(BlackChpokAgentError::Storage)?;
        let id=loop{
            let id=format!("blackchpok_task_{number}");
            if !self.queue.blackchpok_task_exists(&id).map_err(|_|BlackChpokAgentError::Storage)?{break id;}
            number=number.checked_add(1).ok_or(BlackChpokAgentError::Storage)?;
        };
        self.blackchpok_enqueue(id,chat.to_owned(),goal,true,vec![])
    }

    pub(crate) fn blackchpok_dispatch_ready(&mut self,chat:&str)->Result<bool,BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::Idle{return Err(BlackChpokAgentError::InvalidState);}
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
        let workspace=self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        self.queue.blackchpok_dispatch_ready(chat,workspace).map_err(|_|BlackChpokAgentError::Storage)
    }
    pub fn blackchpok_start_next(&mut self, chat: &str) -> Result<bool, BlackChpokAgentError> {
        if self.phase != BlackChpokAgentPhase::Idle { return Err(BlackChpokAgentError::InvalidState); }
        self.tools.blackchpok_verify_root().map_err(BlackChpokAgentError::Tool)?;
        let workspace = self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        let Some(ticket) = self.queue.blackchpok_reserve(chat, workspace).map_err(|_| BlackChpokAgentError::Storage)? else {
            return Ok(false);
        };
        let tasks=self.queue.blackchpok_active_tasks();
        let current=tasks.iter().find(|t| t.spec.id==ticket.id).ok_or(BlackChpokAgentError::Storage)?;
        let goal=current.spec.goal.clone();
        let events=if self.history_enabled{
            blackchpok_prior_results(&self.queue,current)
        }else{Vec::new()};
        if self.recent_context_chat.as_deref()!=Some(chat){
            self.recent_context_paths.clear();self.recent_context_chat=Some(chat.to_owned());
        }
        self.active = Some(BlackChpokAgentActive { ticket, goal, events, last_read: None });
        self.compiler_attempts=0;
        self.phase = BlackChpokAgentPhase::Running;
        Ok(true)
    }

    fn blackchpok_event(&mut self, event: BlackChpokAgentEvent) {
        #[cfg(test)]
        if let BlackChpokAgentEvent::ToolRejected(code)=&event{
            eprintln!("BLACKCHPOK_TOOL_REJECTED {code:?}");
        }
        if let Some(a) = self.active.as_mut() { a.events.push(event); }
    }

    fn blackchpok_ticket(&self) -> Result<BlackChpokTicket, BlackChpokAgentError> {
        self.active.as_ref().map(|a| a.ticket.clone()).ok_or(BlackChpokAgentError::InvalidState)
    }

    fn blackchpok_ensure_live(&mut self) -> Result<BlackChpokTicket, BlackChpokAgentError> {
        let ticket = self.blackchpok_ticket()?;
        let root = self.tools.blackchpok_workspace().to_str().ok_or(BlackChpokAgentError::InvalidState)?;
        if self.queue.blackchpok_authorize_read_scope(&ticket, root).is_err() {
            self.phase = BlackChpokAgentPhase::Fenced;
            self.review = None;
            self.final_text = None;
        self.final_plan = None;
            return Err(BlackChpokAgentError::Storage);
        }
        // The queue ticket binds a path string, not the continued
        // identity of the directory. Recheck the retained root at every
        // model, retrieval, compiler and settlement boundary.
        if let Err(code)=self.tools.blackchpok_verify_root(){
            self.blackchpok_stop()?;
            return Err(BlackChpokAgentError::Tool(code));
        }
        Ok(ticket)
    }

    /// Trusted host supplies the index, model and source; retrieved data
    /// cannot populate last_read or grant edit authority.
    pub(crate) fn blackchpok_index_context(&mut self,index:&mut crate::blackchpok_rag::BlackChpokRagIndex,
        path:&str,embedder:&mut impl crate::blackchpok_rag::BlackChpokLocalEmbedder)->Result<(),crate::blackchpok_rag::BlackChpokRagError>{
        use crate::blackchpok_rag::BlackChpokRagError;
        if self.phase!=BlackChpokAgentPhase::Running{return Err(BlackChpokRagError::Scope);}
        let ticket=self.blackchpok_ensure_live().map_err(|_|BlackChpokRagError::Scope)?;
        index.blackchpok_index_file(&self.tools,&self.queue,&ticket,path,embedder)
    }
    pub(crate) fn blackchpok_retrieve_context(&mut self,index:&crate::blackchpok_rag::BlackChpokRagIndex,
        query:&str,top_k:usize,embedder:&mut impl crate::blackchpok_rag::BlackChpokLocalEmbedder)->Result<usize,crate::blackchpok_rag::BlackChpokRagError>{
        use crate::blackchpok_rag::BlackChpokRagError;
        if self.phase!=BlackChpokAgentPhase::Running{return Err(BlackChpokRagError::Scope);}
        let ticket=self.blackchpok_ensure_live().map_err(|_|BlackChpokRagError::Scope)?;
        // Retire prior retrieval before even a failed new search.
        self.active.as_mut().ok_or(BlackChpokRagError::Scope)?.events
            .retain(|e|!matches!(e,BlackChpokAgentEvent::Retrieved{..}));
        let hits=index.blackchpok_search(&self.tools,&self.queue,&ticket,query,top_k,embedder)?;
        let count=hits.len();
        let active=self.active.as_mut().ok_or(BlackChpokRagError::Scope)?;
        if count>0{
            let event=BlackChpokAgentEvent::Retrieved{hits};
            let used=active.events.iter().map(blackchpok_event_bytes).fold(0usize,usize::saturating_add);
            if active.events.len()>=128||used.saturating_add(blackchpok_event_bytes(&event))>8*1024*1024{return Err(BlackChpokRagError::Capacity);}
            active.events.push(event);
        }
        Ok(count)
    }

    /// Bounded semantic recall from files actually read in this resident
    /// chat. Reopen each through the current ticket, never crawl or persist
    /// the workspace, and never turn retrieved text into an edit preimage.
    pub(crate) fn blackchpok_collect_local_context(&mut self,model:&mut impl BlackChpokLocalModel,stop:&AtomicBool)
        ->Result<usize,BlackChpokAgentError>{
        use crate::blackchpok_rag::{BlackChpokRagError as R,BlackChpokRagIndex};
        if stop.load(Ordering::Acquire){return Err(BlackChpokAgentError::Cancelled);}
        if !self.history_enabled||self.recent_context_paths.is_empty(){return Ok(0);}
        let Some(identity)=model.blackchpok_local_embedding_identity().map(str::to_owned)else{return Ok(0);};
        let ticket=self.blackchpok_ensure_live()?;
        let active=self.active.as_mut().ok_or(BlackChpokAgentError::InvalidState)?;
        active.events.retain(|event|!matches!(event,BlackChpokAgentEvent::Retrieved{..}));
        let goal=active.goal.clone();
        let mut index=BlackChpokRagIndex::blackchpok_new(&ticket.chat_id,&ticket.workspace,&identity)
            .map_err(|_|BlackChpokAgentError::InvalidState)?;
        let mut embedder=BlackChpokAgentEmbedder{model,stop};
        for path in &self.recent_context_paths{
            if stop.load(Ordering::Acquire){return Err(BlackChpokAgentError::Cancelled);}
            match index.blackchpok_index_file_bounded(&self.tools,&self.queue,&ticket,path,&mut embedder,BLACKCHPOK_RECENT_SOURCE_BYTES){
                Ok(())|Err(R::Tool(_)|R::Capacity|R::InvalidInput)=>(),
                Err(R::Embedding) if !stop.load(Ordering::Acquire)=>{
                    // An unavailable embedding adapter does not publish
                    // partial context or start another embedding call.
                    self.blackchpok_ensure_live()?;
                    return Ok(0);
                }
                Err(_) if stop.load(Ordering::Acquire)=>return Err(BlackChpokAgentError::Cancelled),
                Err(_)=>return Err(BlackChpokAgentError::Model(BlackChpokModelError::Unavailable)),
            }
        }
        if stop.load(Ordering::Acquire){return Err(BlackChpokAgentError::Cancelled);}
        // Fresh scope check also catches an invalidation during indexing.
        self.blackchpok_ensure_live()?;
        if index.blackchpok_source_count()==0{return Ok(0);}
        let result=self.blackchpok_retrieve_context(&index,&goal,4,&mut embedder);
        if stop.load(Ordering::Acquire){return Err(BlackChpokAgentError::Cancelled);}
        match result{
            Ok(count)=>Ok(count),
            Err(R::Capacity|R::InvalidInput|R::Embedding)=>Ok(0),
            Err(_)=>Err(BlackChpokAgentError::Model(BlackChpokModelError::Unavailable)),
        }
    }

    /// Optional host-admitted public document data. The transport never
    /// receives the task, workspace, prompt, model or edit authority.
    pub(crate) fn blackchpok_collect_public_research(&mut self,research:&mut crate::blackchpok_public_research::BlackChpokPublicResearch,
        stop:&AtomicBool)->Result<usize,BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::Running{return Err(BlackChpokAgentError::InvalidState);}
        self.blackchpok_ensure_live()?;
        let goal=&self.active.as_ref().ok_or(BlackChpokAgentError::InvalidState)?.goal;
        let documents=match research.blackchpok_search(goal,stop){
            Ok(documents)=>Some(documents),
            Err(error) if error.kind()==std::io::ErrorKind::Interrupted||stop.load(Ordering::Acquire)=>
                return Err(BlackChpokAgentError::Cancelled),
            Err(error) if matches!(error.kind(),std::io::ErrorKind::TimedOut|std::io::ErrorKind::ConnectionRefused)
                &&research.blackchpok_transport_unavailable()=>None,
            Err(_)=>return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::Unavailable)),
        };
        self.blackchpok_ensure_live()?;
        let active=self.active.as_mut().ok_or(BlackChpokAgentError::InvalidState)?;
        active.events.retain(|e|!matches!(e,BlackChpokAgentEvent::PublicResearch{..}|BlackChpokAgentEvent::PublicResearchUnavailable));
        let Some(documents)=documents else{
            // No partial document, retry, alternate provider or invented
            // evidence. The model sees an explicit mandatory observation.
            if active.events.len()>=127{return Err(BlackChpokAgentError::ContextFull);}
            active.events.push(BlackChpokAgentEvent::PublicResearchUnavailable);
            return Ok(0);
        };
        let events=documents.iter().map(|d|BlackChpokAgentEvent::PublicResearch{
            url:d.url.clone(),sha256:d.sha256,text:d.text.clone()
        }).collect::<Vec<_>>();
        let bytes=active.events.iter().chain(&events).map(blackchpok_event_bytes).fold(0usize,usize::saturating_add);
        if active.events.len()+events.len()>=128||bytes>8*1024*1024{return Err(BlackChpokAgentError::ContextFull);}
        let count=events.len();
        active.events.extend(events);
        Ok(count)
    }

    // Recheck exact retrieved excerpt ranges before model input, once per
    // source. A hit is optional context, never edit authority.
    fn blackchpok_revalidate_retrieval(&mut self,ticket:&BlackChpokTicket){
        let Some(active)=self.active.as_mut()else{return;};
        for event in &mut active.events{
        let BlackChpokAgentEvent::Retrieved{hits}=event else{continue;};
        let mut groups=std::collections::BTreeMap::<&str,Vec<usize>>::new();
        for (i,hit) in hits.iter().enumerate(){groups.entry(hit.path.as_str()).or_default().push(i);}
        let mut valid=vec![false;hits.len()];
        for (path,indices) in groups{
            if let Ok(BlackChpokObservation::File{bytes})=self.tools.blackchpok_execute_for_task(
                &self.queue,ticket,BlackChpokRequest::ReadFile{path}){
                for i in indices{
                    let hit=&hits[i];
                    valid[i]=bytes.get(hit.start..hit.end)==Some(hit.text.as_bytes());
                }
            }
        }
        let mut i=0;
        hits.retain(|_|{let keep=valid[i];i+=1;keep});
        }
        active.events.retain(|event|!matches!(event,BlackChpokAgentEvent::Retrieved{hits} if hits.is_empty()));
    }
    /// One foreground step; no sleeps, hidden retries, tool execution while
    /// waiting for approval, or automatic final acceptance. A context/model
    /// failure leaves the task active for host intervention or explicit stop.
    /// Bounded host-controlled execution of one already reserved task.
    /// Manual mode returns at the first review; never grants authority.
    pub(crate) fn blackchpok_run_to_review(&mut self,model:&mut impl BlackChpokLocalModel,
        requested_tokens:u32,max_steps:u32,stop:&AtomicBool)->Result<BlackChpokAgentStep,BlackChpokAgentError>{
        self.blackchpok_drive_to_review(model,requested_tokens,max_steps,stop,|_,_|Ok(false))
    }

    /// Autonomous preparation under an existing independently admitted
    /// compiler policy. Failed Rust candidates feed typed diagnostics back
    /// into the same task, without writing them. Only a verified candidate
    /// reaches edit review. Other file types retain explicit manual review.
    /// Never approves an edit/result or retries uncertain external effects.
    pub(crate) fn blackchpok_run_guardian_to_review(&mut self,model:&mut impl BlackChpokLocalModel,
        backend:&mut impl crate::blackchpok_verification_compiler::BlackChpokCompilerBackend,
        requested_tokens:u32,max_steps:u32,stop:&AtomicBool)->Result<BlackChpokAgentStep,BlackChpokAgentError>{
        use crate::blackchpok_verification_compiler::BlackChpokCompilerState;
        if requested_tokens==0||!(1..=128).contains(&max_steps)||self.phase==BlackChpokAgentPhase::Fenced{
            return Err(BlackChpokAgentError::InvalidState);
        }
        self.blackchpok_check_compiler_authority(backend)?;
        self.blackchpok_drive_to_review(model,requested_tokens,max_steps,stop,|agent,stop|{
            // Never substitute a different compiler profile or silently
            // downgrade to manual approval after a backend failure.
            if agent.compiler_profile.as_deref()!=Some(backend.blackchpok_profile())
                ||backend.blackchpok_check_workspace(agent.tools.blackchpok_workspace()).is_err(){
                return Err(BlackChpokAgentError::Storage);
            }
            let review=agent.review.as_ref().ok_or(BlackChpokAgentError::InvalidState)?;
            if !blackchpok_rust_source(review.blackchpok_path()){return Ok(false);}
            if review.blackchpok_compiler_verified(){return Ok(false);}
            match agent.blackchpok_verify_edit(backend,stop)?{
                BlackChpokCompilerState::Compiled=>Ok(false),
                BlackChpokCompilerState::Failed=>Ok(true),
                BlackChpokCompilerState::Blocked=>Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied)),
            }
        })
    }

    fn blackchpok_fence_run_error<T>(&mut self,error:BlackChpokAgentError)->Result<T,BlackChpokAgentError>{
        // A failed durable stop takes precedence over the original error.
        if self.active.is_some(){self.blackchpok_stop()?;}
        Err(error)
    }

    // One shared step budget across generation, rejected candidates and
    // repair. The gate may only request more generation after diagnostics.
    fn blackchpok_drive_to_review(&mut self,model:&mut impl BlackChpokLocalModel,
        requested_tokens:u32,max_steps:u32,stop:&AtomicBool,
        mut edit_gate:impl FnMut(&mut Self,&AtomicBool)->Result<bool,BlackChpokAgentError>)
        ->Result<BlackChpokAgentStep,BlackChpokAgentError>{
        if requested_tokens==0||!(1..=128).contains(&max_steps)||self.phase==BlackChpokAgentPhase::Fenced{
            return Err(BlackChpokAgentError::InvalidState);
        }
        for _ in 0..max_steps{
            let boundary=match self.blackchpok_step(model,requested_tokens,stop){
                Ok(boundary)=>boundary,
                Err(error)=>return self.blackchpok_fence_run_error(error),
            };
            if matches!(boundary,BlackChpokAgentStep::Idle|BlackChpokAgentStep::Stopped){return Ok(boundary);}
            if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Ok(BlackChpokAgentStep::Stopped);}
            match boundary{
                BlackChpokAgentStep::BlackChpokObservation=>(),
                BlackChpokAgentStep::EditReview=>{
                    let again=match edit_gate(self,stop){
                        Ok(again)=>again,
                        Err(error)=>return self.blackchpok_fence_run_error(error),
                    };
                    if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Ok(BlackChpokAgentStep::Stopped);}
                    if !again{return Ok(boundary);}
                }
                _=>return Ok(boundary),
            }
        }
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Ok(BlackChpokAgentStep::Stopped);}
        self.blackchpok_fence_run_error(BlackChpokAgentError::StepLimit)
    }

    /// Explicit host approval must not publish an outstanding result if
    /// cancellation is already observed before the settlement starts.
    /// An in-progress durable commit is not forcibly interrupted.
    pub(crate) fn blackchpok_review_result_cancellable(&mut self,accept:bool,stop:&AtomicBool)
        ->Result<(),BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::AwaitingResultReview{return Err(BlackChpokAgentError::InvalidState);}
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
        self.blackchpok_review_result(accept)
    }

    /// Hand back the very same queue lease. Closing with a pending review
    /// or active task is an interruption, not successful task settlement.
    /// If durable state is uncertain, refuse handoff; reopen must revalidate.
    pub(crate) fn blackchpok_release_queue(mut self)->Result<BlackChpokNativeQueue,BlackChpokAgentError>{
        if self.active.is_some(){self.blackchpok_stop()?;}
        if self.queue.blackchpok_storage_fault()||self.queue.blackchpok_active_tasks().iter().any(|t|t.status==BlackChpokTaskStatus::Active){
            return Err(BlackChpokAgentError::Storage);
        }
        // Cold result allocations stay released. The IDE reads a selected
        // result through the same pinned queue on its existing I/O worker.
        Ok(self.queue)
    }

    pub fn blackchpok_step(&mut self, model: &mut impl BlackChpokLocalModel, requested_tokens: u32,
                stop: &AtomicBool) -> Result<BlackChpokAgentStep, BlackChpokAgentError> {
        if self.phase == BlackChpokAgentPhase::Idle { return Ok(BlackChpokAgentStep::Idle); }
        if stop.load(Ordering::Acquire) && matches!(self.phase,
            BlackChpokAgentPhase::Running | BlackChpokAgentPhase::AwaitingEditReview | BlackChpokAgentPhase::AwaitingResultReview) {
            self.blackchpok_stop()?;
            return Ok(BlackChpokAgentStep::Stopped);
        }
        match self.phase {
            BlackChpokAgentPhase::AwaitingEditReview => {
                self.blackchpok_ensure_live()?;
                return Ok(BlackChpokAgentStep::EditReview);
            }
            BlackChpokAgentPhase::AwaitingResultReview => {
                self.blackchpok_ensure_live()?;
                return Ok(BlackChpokAgentStep::ResultReview);
            }
            BlackChpokAgentPhase::Fenced => return Err(BlackChpokAgentError::InvalidState),
            BlackChpokAgentPhase::Running => (),
            BlackChpokAgentPhase::Idle => return Ok(BlackChpokAgentStep::Idle),
        }
        let ticket = self.blackchpok_ensure_live()?;
        self.blackchpok_revalidate_retrieval(&ticket);
        self.blackchpok_ensure_live()?;
        let a = self.active.as_ref().ok_or(BlackChpokAgentError::InvalidState)?;
        // Bound retained observations independently of a model's token accounting.
        // Do not silently drop an observation or reinterpret a truncated preimage.
        if a.events.len()>=128||a.events.iter().map(blackchpok_event_bytes).fold(0usize,usize::saturating_add)>8*1024*1024{
            return Err(BlackChpokAgentError::ContextFull);
        }
        let mut prompt = BlackChpokAgentPrompt { goal: &a.goal, events: &a.events, mode: self.tools.blackchpok_mode() };
        let window = model.blackchpok_context_window();
        let mut measured = model.blackchpok_prompt_tokens_cancellable(&prompt,requested_tokens,stop);
        let reduced;
        // Only optional advice may be removed. Guarded reads, tool events
        // and Guardian diagnostics remain exact and ordered.
        let optional=|e:&BlackChpokAgentEvent|matches!(e,BlackChpokAgentEvent::PriorResult{..}|BlackChpokAgentEvent::Retrieved{..}|BlackChpokAgentEvent::PublicResearch{..});
        let needs_room=match &measured{
            Ok(n)=>blackchpok_bounded_output_tokens(window,*n,requested_tokens,None)!=Ok(requested_tokens),
            Err(BlackChpokModelError::ContextUnavailable)=>true,
            _=>false,
        };
        if needs_room&&!stop.load(Ordering::Acquire)&&a.events.iter().any(optional){
            reduced=a.events.iter().filter(|e|!optional(e)).cloned().collect::<Vec<_>>();
            prompt=BlackChpokAgentPrompt{goal:&a.goal,events:&reduced,mode:self.tools.blackchpok_mode()};
            measured=model.blackchpok_prompt_tokens_cancellable(&prompt,requested_tokens,stop);
        }
        // Measurement may fail while a stop arrives. Fence before errors,
        // budget checks or any tool action, using existing durable recovery.
        if stop.load(Ordering::Acquire) || matches!(&measured, Err(BlackChpokModelError::Cancelled)) {
            self.blackchpok_stop()?;
            return Ok(BlackChpokAgentStep::Stopped);
        }
        let used = measured.map_err(BlackChpokAgentError::Model)?;
        let output = blackchpok_bounded_output_tokens(window, used, requested_tokens, None)
            .map_err(|_| BlackChpokAgentError::ContextFull)?;
        if stop.load(Ordering::Acquire) { self.blackchpok_stop()?; return Ok(BlackChpokAgentStep::Stopped); }
        // Token measurement can be slow. Do not start generation with
        // an already invalidated workspace. The immutable prompt borrow
        // is still live here, so use the retained root check directly.
        if let Err(code)=self.tools.blackchpok_verify_root(){
            self.blackchpok_stop()?;
            return Err(BlackChpokAgentError::Tool(code));
        }
        let generated = model.blackchpok_generate(&prompt, output, stop);
        if stop.load(Ordering::Acquire) || matches!(&generated, Err(BlackChpokModelError::Cancelled)) {
            self.blackchpok_stop()?;
            return Ok(BlackChpokAgentStep::Stopped);
        }
        let action=generated.map_err(BlackChpokAgentError::Model)?;
        self.blackchpok_ensure_live()?;
        if match &action{
            BlackChpokAgentAction::Read{path}|BlackChpokAgentAction::List{path}|BlackChpokAgentAction::EditExact{path,..}|BlackChpokAgentAction::EditLines{path,..}=>path.len()>4096,
            BlackChpokAgentAction::Final{..}|BlackChpokAgentAction::Plan{..}=>false,
        }{
            self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::LimitExceeded));
            return Ok(BlackChpokAgentStep::BlackChpokObservation);
        }
        match action {
            BlackChpokAgentAction::Read { path } => {
                if let Some(a) = self.active.as_mut() { a.last_read = None; }
                match self.tools.blackchpok_execute_for_task(&self.queue, &ticket, BlackChpokRequest::ReadFile { path: &path }) {
                    Ok(BlackChpokObservation::File { bytes }) => match String::from_utf8(bytes) {
                        Ok(text) if !text.contains('\0') => {
                            self.active.as_mut().unwrap().last_read = Some((path.clone(), text.as_bytes().to_vec()));
                            if self.history_enabled&&model.blackchpok_local_embedding_identity().is_some(){
                                self.recent_context_paths.retain(|known|known!=&path);
                                if !text.trim().is_empty()&&text.len()<=BLACKCHPOK_RECENT_SOURCE_BYTES{
                                    self.recent_context_paths.insert(0,path.clone());
                                    self.recent_context_paths.truncate(BLACKCHPOK_RECENT_SOURCE_COUNT);
                                }
                            }
                            self.blackchpok_event(BlackChpokAgentEvent::Read { path, text });
                        }
                        _ => self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::InvalidArguments)),
                    },
                    Err(e) => self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(e)),
                    _ => return Err(BlackChpokAgentError::InvalidState),
                }
            }
            BlackChpokAgentAction::List { path } => {
                match self.tools.blackchpok_execute_for_task(&self.queue, &ticket, BlackChpokRequest::ListDir { path: &path }) {
                    Ok(BlackChpokObservation::Directory { entries }) => {
                        self.blackchpok_event(BlackChpokAgentEvent::Directory { path, entries: blackchpok_directory(entries) });
                    }
                    Err(e) => self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(e)),
                    _ => return Err(BlackChpokAgentError::InvalidState),
                }
            }
            BlackChpokAgentAction::EditExact { path, old, new, replace_all } => {
                return self.blackchpok_propose(&ticket, &path, BlackChpokEdit::Exact { old: &old, new: &new, replace_all });
            }
            BlackChpokAgentAction::EditLines { path, start, end, replacement } => {
                return self.blackchpok_propose(&ticket, &path, BlackChpokEdit::Lines { start, end, replacement: &replacement });
            }
            BlackChpokAgentAction::Plan { text, goals } => {
                // A host-selected Guardian compiler policy also permits
                // planning. The queue requires a user task with no effect
                // receipts, and each child retains explicit edit review.
                // Manual unverified Workspace mode remains excluded.
                let planning_allowed=self.tools.blackchpok_mode()==BlackChpokPermissionMode::ReadOnly
                    ||(self.tools.blackchpok_mode()==BlackChpokPermissionMode::Workspace&&self.compiler_profile.is_some());
                if !planning_allowed||text.trim().is_empty()||text.len()>8192||text.contains('\0')
                    ||self.queue.blackchpok_plan_specs(&ticket,&goals).is_err(){
                    self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::InvalidArguments));
                }else{
                    // Render the exact child goals in the same explicit
                    // review as the plan. No hidden tasks or IDs from model.
                    let mut preview=format!("{}\n\n[BlackChpok plan: {} sequential tasks]",text,goals.len());
                    for (i,goal) in goals.iter().enumerate(){preview.push_str(&format!("\n{}. {:?}",i+1,goal));}
                    self.final_text=Some(preview);
                    self.final_plan=Some(goals);
                    self.phase=BlackChpokAgentPhase::AwaitingResultReview;
                    return Ok(BlackChpokAgentStep::ResultReview);
                }
            }
            BlackChpokAgentAction::Final { text } => {
                // Queue's result storage is bounded. Never silently truncate
                // a model reply or let it directly mark the task done.
                if text.trim().is_empty() || text.len() > 1024 * 1024 {
                    self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::InvalidArguments));
                } else {
                    self.final_plan=None;
                    self.final_text = Some(text);
                    self.phase = BlackChpokAgentPhase::AwaitingResultReview;
                    return Ok(BlackChpokAgentStep::ResultReview);
                }
            }
        }
        Ok(BlackChpokAgentStep::BlackChpokObservation)
    }

    fn blackchpok_propose(&mut self, ticket: &BlackChpokTicket, path: &str, edit: BlackChpokEdit<'_>) -> Result<BlackChpokAgentStep, BlackChpokAgentError> {
        let Some((read_path, bytes)) = self.active.as_ref().and_then(|a| a.last_read.as_ref()) else {
            self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::StaleRevision)); return Ok(BlackChpokAgentStep::BlackChpokObservation);
        };
        if read_path != path {
            self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::StaleRevision)); return Ok(BlackChpokAgentStep::BlackChpokObservation);
        }
        match self.tools.blackchpok_prepare_reviewed_edit(&self.queue, ticket, path, bytes, edit) {
            Ok(review) => {
                self.review = Some(review);
                self.blackchpok_event(BlackChpokAgentEvent::EditProposed { path: path.to_owned() });
                self.phase = BlackChpokAgentPhase::AwaitingEditReview;
                Ok(BlackChpokAgentStep::EditReview)
            }
            Err(e) => { self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(e)); Ok(BlackChpokAgentStep::BlackChpokObservation) }
        }
    }

    /// Host sets the immutable task policy before dispatch. This does not
    /// approve or execute a backend. Manual review mode remains distinct.
    pub(crate) fn blackchpok_require_compiler(&mut self,profile:&str)->Result<(),BlackChpokAgentError>{
        if self.phase!=BlackChpokAgentPhase::Idle||!crate::blackchpok_verification_compiler::blackchpok_valid_compiler_profile(profile)
            ||self.compiler_profile.as_deref().is_some_and(|existing|existing!=profile){
            return Err(BlackChpokAgentError::InvalidState);
        }
        self.compiler_profile=Some(profile.into());Ok(())
    }
    // Recheck the independently supplied backend at the effect boundary.
    // A receipt remains exact source evidence, never a fresh host grant.
    pub(crate) fn blackchpok_check_compiler_authority(&mut self,
        backend:&impl crate::blackchpok_verification_compiler::BlackChpokCompilerBackend)->Result<(),BlackChpokAgentError>{
        if self.compiler_profile.as_deref()!=Some(backend.blackchpok_profile())
            ||backend.blackchpok_check_workspace(self.tools.blackchpok_workspace()).is_err(){
            return self.blackchpok_fence_run_error(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        Ok(())
    }
    /// Explicit foreground step against an independently admitted sandbox.
    /// Failed candidates return bounded typed diagnostics, not edit authority.
    pub(crate) fn blackchpok_verify_edit(&mut self,backend:&mut impl crate::blackchpok_verification_compiler::BlackChpokCompilerBackend,
        stop:&AtomicBool)->Result<crate::blackchpok_verification_compiler::BlackChpokCompilerState,BlackChpokAgentError>{
        use crate::blackchpok_verification_compiler::{blackchpok_verify_candidate,BlackChpokCompilerError,BlackChpokCompilerState};
        if self.phase!=BlackChpokAgentPhase::AwaitingEditReview{return Err(BlackChpokAgentError::InvalidState);}
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
        if self.compiler_attempts>=8{return Err(BlackChpokAgentError::InvalidState);}
        self.blackchpok_ensure_live()?;
        let profile=self.compiler_profile.clone().ok_or(BlackChpokAgentError::InvalidState)?;
        let review=self.review.as_ref().ok_or(BlackChpokAgentError::InvalidState)?;
        let path=review.blackchpok_path().to_owned();
        if !blackchpok_rust_source(&path)||review.blackchpok_proposed().len()>65536{return Err(BlackChpokAgentError::InvalidState);}
        let candidate=std::str::from_utf8(review.blackchpok_proposed()).map_err(|_|BlackChpokAgentError::InvalidState)?.to_owned();
        // An explicit recheck invalidates the previous receipt before any
        // backend call. Unavailable or mismatched backend cannot leave a
        // stale successful proof authorizing publication.
        self.review.as_mut().ok_or(BlackChpokAgentError::InvalidState)?.blackchpok_clear_compiler_receipt();
        if backend.blackchpok_check_workspace(self.tools.blackchpok_workspace()).is_err(){
            return self.blackchpok_fence_run_error(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        self.compiler_attempts+=1;
        let result=blackchpok_verify_candidate(backend,&profile,&candidate,stop);
        let receipt=match result{
            Err(BlackChpokCompilerError::Uncertain)=>{self.blackchpok_stop()?;return Err(BlackChpokAgentError::Storage);}
            _ if stop.load(Ordering::Acquire)=>{self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
            Ok(r)=>r,
            Err(BlackChpokCompilerError::Cancelled)=>{self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
            Err(_)=>return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::Unavailable)),
        };
        self.blackchpok_ensure_live()?;
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
        let state=receipt.blackchpok_state();
        if state==BlackChpokCompilerState::Compiled{
            self.review.as_mut().ok_or(BlackChpokAgentError::InvalidState)?
                .blackchpok_attach_compiler_receipt(&receipt,&profile).map_err(BlackChpokAgentError::Tool)?;
        }else{
            let repair=receipt.blackchpok_additive_repair(&candidate).or_else(||{
                if state!=BlackChpokCompilerState::Failed{return None;}
                let active=self.active.as_ref()?;
                blackchpok_better_failed_seed(&active.events,&path,&candidate,
                    receipt.blackchpok_codes(),receipt.blackchpok_locations())
            });
            self.review=None;
            self.blackchpok_event(BlackChpokAgentEvent::CompilerDiagnostic{path,state,codes:receipt.blackchpok_codes().to_vec(),
                locations:receipt.blackchpok_locations().to_vec(),candidate,repair});
            self.phase=BlackChpokAgentPhase::Running;
        }
        Ok(state)
    }
    /// Worker-only approval after the host has displayed the exact edit.
    /// IDs are scoped by durable attempt and the next journal ordinal;
    /// they are identifiers, not secrets or authentication tokens. The
    /// existing exact evidence, scope and revision checks grant authority.
    pub(crate) fn blackchpok_approve_worker_edit(&mut self,stop:&AtomicBool)->Result<(),BlackChpokAgentError>{
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
        let ticket=self.blackchpok_ensure_live()?;
        let task=self.queue.blackchpok_active_tasks().iter().find(|t|t.spec.id==ticket.id).ok_or(BlackChpokAgentError::Storage)?;
        let ordinal=task.blackchpok_receipts().ok_or(BlackChpokAgentError::Storage)?.len().checked_add(1)
            .and_then(|n|u32::try_from(n).ok()).ok_or(BlackChpokAgentError::Storage)?;
        let mut id=[0u8;16];
        id[..8].copy_from_slice(&ticket.attempt.to_le_bytes());
        id[8..12].copy_from_slice(&ordinal.to_le_bytes());
        id[15]=1;
        let mut binding=id;binding[15]=2;
        if stop.load(Ordering::Acquire){self.blackchpok_stop()?;return Err(BlackChpokAgentError::Cancelled);}
        self.blackchpok_review_edit(true,id,binding)?.ok_or(BlackChpokAgentError::Storage)?;
        Ok(())
    }

    /// Trusted UI/host decision. IDs must be allocated by the host, not
    /// supplied by model output. A rejected review never claims an effect.
    pub fn blackchpok_review_edit(&mut self, approve: bool, id: BlackChpokOperationId, binding: BlackChpokOperationId)
        -> Result<Option<BlackChpokEditReceipt>, BlackChpokAgentError>
    {
        if self.phase != BlackChpokAgentPhase::AwaitingEditReview { return Err(BlackChpokAgentError::InvalidState); }
        self.blackchpok_ensure_live()?;
        if approve&&self.compiler_profile.is_some()&&self.review.as_ref().is_some_and(|r|blackchpok_rust_source(r.blackchpok_path())&&!r.blackchpok_compiler_verified()){
            return Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied));
        }
        let review = self.review.take().ok_or(BlackChpokAgentError::InvalidState)?;
        let path = review.blackchpok_path().to_owned();
        self.active.as_mut().unwrap().last_read = None;
        if !approve {
            self.blackchpok_event(BlackChpokAgentEvent::EditRejected { path });
            self.phase = BlackChpokAgentPhase::Running;
            return Ok(None);
        }
        match self.tools.blackchpok_commit_reviewed_edit(&mut self.queue, review, id, binding) {
            Ok(receipt) => {
                self.blackchpok_event(BlackChpokAgentEvent::EditApplied { path });
                self.phase = BlackChpokAgentPhase::Running;
                Ok(Some(receipt))
            }
            Err(e) => {
                self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(e));
                let ticket = self.blackchpok_ticket()?;
                if e == BlackChpokToolCode::UncertainEffect || self.queue.blackchpok_storage_fault()
                    || self.queue.blackchpok_active_tasks().iter().any(|t| t.recovery_required) {
                    self.phase = BlackChpokAgentPhase::Fenced;
                } else {
                    self.phase = BlackChpokAgentPhase::Running;
                    self.blackchpok_ensure_live()?;
                }
                let _ = ticket;
                Err(BlackChpokAgentError::Tool(e))
            }
        }
    }

    /// Host independently verifies the task outcome. Rejecting a final
    /// proposal returns control to the model, without marking completion.
    pub fn blackchpok_review_result(&mut self, accept: bool) -> Result<(), BlackChpokAgentError> {
        if self.phase != BlackChpokAgentPhase::AwaitingResultReview { return Err(BlackChpokAgentError::InvalidState); }
        let ticket = self.blackchpok_ensure_live()?;
        if !accept {
            self.final_text = None;
        self.final_plan = None;
            self.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::InvalidArguments));
            self.phase = BlackChpokAgentPhase::Running;
            return Ok(());
        }
        let text = self.final_text.as_ref().ok_or(BlackChpokAgentError::InvalidState)?.clone();
        let settled=if let Some(goals)=self.final_plan.as_ref(){
            self.queue.blackchpok_settle_plan(&ticket,text,goals)
        }else{self.queue.blackchpok_settle_verified(&ticket, BlackChpokVerifiedOutcome::Completed, text)};
        if settled.is_err() {
            self.phase = BlackChpokAgentPhase::Fenced;
            return Err(BlackChpokAgentError::Storage);
        }
        self.final_text = None;
        self.final_plan = None;
        self.active = None;
        self.phase = BlackChpokAgentPhase::Idle;
        // A failed archive must not repeat or roll back an accepted task.
        // The result was already durably settled; stop this session and
        // return the queue with the committed result intact.
        if self.history_enabled{
            self.queue.blackchpok_archive_accepted(&ticket).map_err(|_|BlackChpokAgentError::Storage)?;
            self.queue.blackchpok_evict_cold(&ticket.workspace).map_err(|_|BlackChpokAgentError::Storage)?;
        }
        Ok(())
    }

    /// Explicit stop preserves uncertain work, never auto-requeues it.
    pub fn blackchpok_stop(&mut self) -> Result<(), BlackChpokAgentError> {
        if self.phase == BlackChpokAgentPhase::Idle { return Ok(()); }
        let ticket = self.blackchpok_ticket()?;
        self.review = None;
        self.final_text = None;
        self.final_plan = None;
        self.phase = BlackChpokAgentPhase::Fenced;
        if self.queue.blackchpok_active_tasks().iter().any(|t| t.spec.id == ticket.id && t.status == BlackChpokTaskStatus::Active) {
            self.queue.blackchpok_interrupt(&ticket).map_err(|_| BlackChpokAgentError::Storage)?;
        }
        Ok(())
    }
}

fn blackchpok_rust_source(path:&str)->bool{
    Path::new(path).extension().is_some_and(|ext|ext.eq_ignore_ascii_case("rs"))
}
/// Reuse accepted task history as bounded optional chat memory. Exact
/// scope, resolved journals and direct dependencies first, then most
/// recently reserved accepted tasks. Never mutate or summarize the ledger.
// Exact bounded excerpts, never summaries or changes to accepted records.
fn blackchpok_memory_excerpt(result:&str,query:&str,budget:usize)->Option<String>{
    if result.contains('\0')||budget==0{return None;}
    if result.len()<=budget{return Some(result.to_owned());}
    let limit=budget.checked_sub(96)?.min(2048);
    if limit<64{return None;}
    let mut start=0;
    while start<result.len(){
        let mut end=start.saturating_add(32768).min(result.len());
        while !result.is_char_boundary(end){end-=1;}
        let part=&result[start..end];
        if let Some(span)=blackchpok_reference_passage(part,query,limit){
            let from=start+span.start;let to=start+span.end;
            let text=format!("[BlackChpok archived excerpt bytes {from}..{to} of {}]\n{}",result.len(),&result[from..to]);
            return (text.len()<=budget).then_some(text);
        }
        if end==result.len(){break;}
        let mut next=end.saturating_sub(256);
        while !result.is_char_boundary(next){next+=1;}
        if next<=start{break;}
        start=next;
    }
    let mut end=limit.min(result.len());while !result.is_char_boundary(end){end-=1;}
    let text=format!("[BlackChpok archived excerpt bytes 0..{end} of {}]\n{}",result.len(),&result[..end]);
    (text.len()<=budget).then_some(text)
}
fn blackchpok_prior_results(queue:&BlackChpokNativeQueue,
    current:&crate::blackchpok_queue::BlackChpokTask)->Vec<BlackChpokAgentEvent>{
    let eligible=|t:&crate::blackchpok_queue::BlackChpokTask|t.spec.id!=current.spec.id
        &&t.spec.chat_id==current.spec.chat_id&&t.spec.workspace==current.spec.workspace
        &&t.status==BlackChpokTaskStatus::Done&&!t.recovery_required
        &&t.blackchpok_journal_summary().is_some_and(|s|s.pending==0&&s.uncertain==0);
    // Bounded local lexical relevance, not an embedding/semantic claim.
    // Direct dependencies outrank matches, matches outrank recent fallback.
    let terms=current.spec.goal.split(|c:char|!c.is_alphanumeric()&&c!='_')
        .filter(|s|s.len()<=128&&s.chars().count()>=3).take(24).map(str::to_lowercase)
        .collect::<std::collections::BTreeSet<_>>();
    // Rank the inexpensive metadata/hot result first. Keep a bounded
    // candidate set; each admitted record is read and validated only once.
    let score=|goal:&str,result:&str|{
        goal.split(|c:char|!c.is_alphanumeric()&&c!='_')
            .chain(result.split(|c:char|!c.is_alphanumeric()&&c!='_'))
            .take(4096).filter_map(|word|{
                if word.len()>128{return None;}
                let lower=word.to_lowercase();
                terms.contains(&lower).then_some(lower)
            }).collect::<std::collections::BTreeSet<_>>().len()
    };
    // Keep the best 64 hot and best 32 cold candidates in two bounded
    // min-heaps. Merging these is equivalent to the prior full sort/quota.
    type BlackChpokRank=(bool,usize,u64,usize,String);
    let mut hot=std::collections::BinaryHeap::<std::cmp::Reverse<BlackChpokRank>>::new();
    let mut cold=std::collections::BinaryHeap::<std::cmp::Reverse<BlackChpokRank>>::new();
    let direct:std::collections::HashSet<&str>=current.spec.dependencies.iter().map(String::as_str).collect();
    if queue.blackchpok_visit_recall_goals(&current.spec.chat_id,&current.spec.workspace,&terms,|i,t,goal,result,metadata|{
        if !eligible(t){return;}
        let (goal_eligible,result_len,is_cold)=metadata;
        if !goal_eligible||result_len==0{return;}
        let rank=std::cmp::Reverse((direct.contains(t.spec.id.as_str()),score(goal,result),t.attempt,i,t.spec.id.clone()));
        let (heap,limit)=if is_cold{(&mut cold,32)}else{(&mut hot,64)};
        if heap.len()<limit{heap.push(rank);}
        else if heap.peek().is_some_and(|worst|rank.0>worst.0){heap.pop();heap.push(rank);}
    }).is_err(){return Vec::new();}
    let mut ranked=hot.into_iter().chain(cold).map(|r|r.0).collect::<Vec<_>>();
    ranked.sort_unstable_by(|a,b|b.cmp(a));
    let tickets=ranked.into_iter().take(64).map(|(_,_,attempt,_,id)|BlackChpokTicket{id,
        chat_id:current.spec.chat_id.clone(),workspace:current.spec.workspace.clone(),attempt}).collect::<Vec<_>>();
    let mut verified=Vec::new();
    if queue.blackchpok_visit_history(&tickets,|i,record|{
        let Ok((goal,result))=record else{return;};
        let task=&tickets[i];
        let overhead=task.id.len().saturating_add(goal.len());
        let Some(budget)=8192usize.checked_sub(overhead)else{return;};
        let relevance=score(&goal,&result);
        // Retain only bounded exact excerpts, not all candidate payloads.
        let Some(excerpt)=blackchpok_memory_excerpt(&result,&current.spec.goal,budget.min(2048))else{return;};
        verified.push((task,relevance,goal,excerpt));
    }).is_err(){return Vec::new();}
    verified.sort_unstable_by(|(a,sa,..),(b,sb,..)|current.spec.dependencies.contains(&b.id)
        .cmp(&current.spec.dependencies.contains(&a.id)).then_with(||sb.cmp(sa))
        .then_with(||b.attempt.cmp(&a.attempt)));
    let mut remaining=8192usize;
    let mut out=Vec::new();
    for (task,_,goal,result) in verified{
        if out.len()==4{break;}
        let size=task.id.len().saturating_add(goal.len()).saturating_add(result.len());
        if size>remaining{continue;}
        remaining-=size;
        out.push(BlackChpokAgentEvent::PriorResult{task_id:task.id.clone(),goal,result});
    }
    out
}
/// Historical repair seed selection is advice, not proof of correctness.
/// Compare only uncapped, typed, same-read failed candidates with a strict
/// diagnostic-code subset. A fresh guarded edit and compile are mandatory.
fn blackchpok_better_failed_seed(events:&[BlackChpokAgentEvent],path:&str,latest:&str,
    codes:&[String],locations:&[crate::blackchpok_verification_compiler::BlackChpokCompilerLocation])->Option<String>{
    use crate::blackchpok_verification_compiler::{BlackChpokCompilerLocation,BlackChpokCompilerState};
    let comparable=|c:&[String],l:&[BlackChpokCompilerLocation]|!c.is_empty()&&c.len()<32
        &&!l.is_empty()&&l.len()<16&&l.iter().all(|v|c.contains(&v.code))
        &&c.iter().all(|code|l.iter().any(|v|&v.code==code));
    if !comparable(codes,locations){return None;}
    let mut best:Option<(&str,usize)>=None;
    for event in events.iter().rev(){
        match event{
            BlackChpokAgentEvent::Read{..}|BlackChpokAgentEvent::EditApplied{..}|BlackChpokAgentEvent::EditRejected{..}=>break,
            BlackChpokAgentEvent::CompilerDiagnostic{path:p,state:BlackChpokCompilerState::Failed,codes:c,locations:l,candidate,..}
                if p==path&&candidate!=latest&&comparable(c,l)&&c.len()<codes.len()
                    &&c.iter().all(|v|codes.contains(v))=>{
                if best.is_none_or(|(_,size)|c.len()<size){best=Some((candidate.as_str(),c.len()));}
            }
            _=>(),
        }
    }
    best.map(|(source,_)|source.to_owned())
}
fn blackchpok_event_bytes(event:&BlackChpokAgentEvent)->usize{
    match event{
        BlackChpokAgentEvent::Read{path,text}=>path.len().saturating_add(text.len()),
        BlackChpokAgentEvent::Directory{path,entries}=>entries.iter().fold(path.len(),|n,(name,_)|n.saturating_add(name.len()+1)),
        BlackChpokAgentEvent::EditProposed{path}|BlackChpokAgentEvent::EditApplied{path}|BlackChpokAgentEvent::EditRejected{path}=>path.len(),
        BlackChpokAgentEvent::ToolRejected(_)|BlackChpokAgentEvent::PublicResearchUnavailable=>1,
        BlackChpokAgentEvent::CompilerDiagnostic{path,codes,locations,candidate,repair,..}=>path.len().saturating_add(candidate.len()).saturating_add(repair.as_ref().map_or(0,|s|s.len())).saturating_add(codes.len()*8+locations.len()*64),
        BlackChpokAgentEvent::PriorResult{task_id,goal,result}=>task_id.len().saturating_add(goal.len()).saturating_add(result.len()),
        BlackChpokAgentEvent::PublicResearch{url,text,..}=>url.len().saturating_add(text.len()).saturating_add(32),
        BlackChpokAgentEvent::Retrieved{hits}=>hits.iter().fold(0usize,|n,h|n.saturating_add(h.path.len()).saturating_add(h.text.len()).saturating_add(32)),
    }
}
fn blackchpok_directory(entries: Vec<BlackChpokEntry>) -> Vec<(String, bool)> {
    entries.into_iter().map(|e| (e.name, e.kind == crate::blackchpok_verification::BlackChpokEntryKind::Directory)).collect()
}

#[cfg(test)]
mod blackchpok_tests {
    use super::*;
    use std::{collections::VecDeque, fs, path::PathBuf, sync::atomic::AtomicU64};
    static BLACKCHPOK_SEQ: AtomicU64 = AtomicU64::new(0);
    struct BlackChpokTemp(PathBuf);
    impl BlackChpokTemp {
        fn blackchpok_new() -> Self {
            let p=std::env::temp_dir().canonicalize().unwrap().join(format!("chpok-agent-{}-{}-{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                BLACKCHPOK_SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&p).unwrap(); Self(p)
        }
    }
    impl Drop for BlackChpokTemp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }

    // Deterministic test adapter, not an inference runtime.
    struct BlackChpokScript { actions: VecDeque<BlackChpokAgentAction>, used: u32, calls: usize, output: u32 }
    impl BlackChpokScript {
        fn blackchpok_new(actions: Vec<BlackChpokAgentAction>) -> Self { Self{actions:actions.into(),used:500,calls:0,output:0} }
    }
    impl BlackChpokLocalModel for BlackChpokScript {
        fn blackchpok_context_window(&self)->u32 { 2048 }
        fn blackchpok_prompt_tokens(&mut self,_:&BlackChpokAgentPrompt<'_>)->Result<u32,BlackChpokModelError> { Ok(self.used) }
        fn blackchpok_generate(&mut self,_:&BlackChpokAgentPrompt<'_>,max:u32,_:&AtomicBool)->Result<BlackChpokAgentAction,BlackChpokModelError> {
            self.calls+=1;self.output=max;self.actions.pop_front().ok_or(BlackChpokModelError::Unavailable)
        }
    }
    fn blackchpok_setup(mode:BlackChpokPermissionMode)->(BlackChpokTemp,BlackChpokTemp,BlackChpokAgent) {
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        fs::write(w.0.join("a.rs"),b"one\r\ntwo\r\n").unwrap();
        let mut a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,mode).unwrap();
        a.blackchpok_enqueue("job".into(),"chat".into(),"edit second line".into(),true,vec![]).unwrap();
        assert!(a.blackchpok_start_next("chat").unwrap());
        (p,w,a)
    }
    #[test]
    fn blackchpok_resident_semantic_recall_is_scoped_current_and_non_authoritative(){
        struct BlackChpokRecallModel{script:BlackChpokScript,embeddings:usize}
        impl BlackChpokLocalModel for BlackChpokRecallModel{
            fn blackchpok_context_window(&self)->u32{2048}
            fn blackchpok_prompt_tokens(&mut self,p:&BlackChpokAgentPrompt<'_>)->Result<u32,BlackChpokModelError>{self.script.blackchpok_prompt_tokens(p)}
            fn blackchpok_generate(&mut self,p:&BlackChpokAgentPrompt<'_>,max:u32,stop:&AtomicBool)->Result<BlackChpokAgentAction,BlackChpokModelError>{self.script.blackchpok_generate(p,max,stop)}
            fn blackchpok_local_embedding_identity(&self)->Option<&str>{Some("synthetic-recall")}
            fn blackchpok_local_embedding(&mut self,_:&str,_:&AtomicBool)->Result<Vec<f64>,crate::blackchpok_rag::BlackChpokRagError>{
                self.embeddings+=1;Ok(vec![1.,0.])
            }
        }
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        fs::write(w.0.join("a.rs"),"fn first() {}").unwrap();
        let mut a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        a.blackchpok_enable_history().unwrap();
        a.blackchpok_enqueue("first".into(),"chat".into(),"read source".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("chat").unwrap();
        let stop=AtomicBool::new(false);
        let mut model=BlackChpokRecallModel{script:BlackChpokScript::blackchpok_new(vec![blackchpok_read(),BlackChpokAgentAction::Final{text:"done".into()},BlackChpokAgentAction::Final{text:"next".into()}]),embeddings:0};
        assert_eq!(a.blackchpok_collect_local_context(&mut model,&stop),Ok(0));
        a.blackchpok_step(&mut model,128,&stop).unwrap();
        a.blackchpok_step(&mut model,128,&stop).unwrap();
        a.blackchpok_review_result(true).unwrap();
        fs::write(w.0.join("a.rs"),"fn second() {}").unwrap();
        a.blackchpok_enqueue("second".into(),"chat".into(),"recall source".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("chat").unwrap();
        assert_eq!(a.blackchpok_collect_local_context(&mut model,&stop),Ok(1));
        assert_eq!(model.embeddings,2);
        assert!(a.active.as_ref().unwrap().last_read.is_none());
        assert!(a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::Retrieved{hits} if hits[0].text=="fn second() {}")));
        // A later observation must not hide stale optional retrieval.
        a.blackchpok_event(BlackChpokAgentEvent::PublicResearchUnavailable);
        fs::write(w.0.join("a.rs"),"fn third() {}").unwrap();
        a.blackchpok_step(&mut model,128,&stop).unwrap();
        assert!(!a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::Retrieved{..})));
        a.blackchpok_review_result(true).unwrap();
        a.blackchpok_enqueue("third".into(),"other".into(),"different chat".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("other").unwrap();
        assert_eq!(a.blackchpok_collect_local_context(&mut model,&stop),Ok(0));
        assert_eq!(model.embeddings,2);
        stop.store(true,Ordering::Release);
        assert_eq!(a.blackchpok_collect_local_context(&mut model,&stop),Err(BlackChpokAgentError::Cancelled));
    }
    fn blackchpok_read()->BlackChpokAgentAction {BlackChpokAgentAction::Read{path:"a.rs".into()}}
    fn blackchpok_edit()->BlackChpokAgentAction {BlackChpokAgentAction::EditLines{path:"a.rs".into(),start:2,end:2,replacement:"three".into()}}
    #[cfg(unix)]
    #[test]
    fn blackchpok_hot_goal_rejects_replaced_workspace_before_dedup_or_commit(){
        let (_p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let backup=BlackChpokTemp::blackchpok_new();
        let moved=backup.0.join("original");
        fs::rename(&w.0,&moved).unwrap();
        fs::create_dir(&w.0).unwrap();
        for goal in ["edit second line","new priority"]{
            assert_eq!(agent.blackchpok_enqueue_hot_goal("chat",goal.into()),
                Err(BlackChpokAgentError::Tool(BlackChpokToolCode::StaleRevision)));
        }
        assert_eq!(agent.blackchpok_tasks().len(),1);
        fs::remove_dir(&w.0).unwrap();
        fs::rename(&moved,&w.0).unwrap();
        agent.blackchpok_enqueue_hot_goal("chat","new priority".into()).unwrap();
        assert_eq!(agent.blackchpok_tasks().len(),2);
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_history_rejects_replaced_workspace_before_recovery(){
        let p=BlackChpokTemp::blackchpok_new();
        let w=BlackChpokTemp::blackchpok_new();
        let mut agent=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        let backup=BlackChpokTemp::blackchpok_new();
        let moved=backup.0.join("original");
        fs::rename(&w.0,&moved).unwrap();
        fs::create_dir(&w.0).unwrap();
        assert_eq!(agent.blackchpok_enable_history(),
            Err(BlackChpokAgentError::Tool(BlackChpokToolCode::StaleRevision)));
        assert!(!agent.history_enabled);
        fs::remove_dir(&w.0).unwrap();
        fs::rename(&moved,&w.0).unwrap();
        agent.blackchpok_enable_history().unwrap();
        assert!(agent.history_enabled);
    }
    #[cfg(unix)]
    #[test]
    fn blackchpok_replaced_root_fences_model_and_review_before_settlement(){
        for stage in 0..3{
            let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
            let stop=AtomicBool::new(false);
            let mut model=BlackChpokScript::blackchpok_new(vec![
                BlackChpokAgentAction::Final{text:"must not settle".into()}]);
            if stage!=0{
                assert_eq!(agent.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::ResultReview));
            }
            let backup=BlackChpokTemp::blackchpok_new();
            let moved=backup.0.join("original");
            fs::rename(&w.0,&moved).unwrap();
            fs::create_dir(&w.0).unwrap();
            let result=if stage==2{
                agent.blackchpok_review_result_cancellable(true,&stop)
            }else{
                agent.blackchpok_step(&mut model,100,&stop).map(|_|())
            };
            assert_eq!(result,Err(BlackChpokAgentError::Tool(BlackChpokToolCode::StaleRevision)));
            assert_eq!(model.calls,usize::from(stage!=0));
            assert!(agent.blackchpok_result_review().is_none());
            assert!(agent.blackchpok_edit_review().is_none());
            fs::remove_dir(&w.0).unwrap();
            fs::rename(&moved,&w.0).unwrap();
            drop(agent.blackchpok_release_queue().unwrap());
            let queue=BlackChpokNativeQueue::blackchpok_open_indexed(&p.0).unwrap();
            let task=&queue.blackchpok_tasks()[0];
            assert!(task.recovery_required);
            assert_eq!(task.status,BlackChpokTaskStatus::Paused);
            assert!(task.result.is_empty());
            assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        }
    }
    #[test]
    fn blackchpok_failed_seed_only_uses_strict_same_read_diagnostic_subset(){
        use crate::blackchpok_verification_compiler::{BlackChpokCompilerLocation,BlackChpokCompilerState};
        let diagnostic=|path:&str,text:&str,codes:&[&str]|BlackChpokAgentEvent::CompilerDiagnostic{
            path:path.into(),state:BlackChpokCompilerState::Failed,candidate:text.into(),repair:None,
            codes:codes.iter().map(|s|s.to_string()).collect(),
            locations:codes.iter().map(|s|BlackChpokCompilerLocation{code:s.to_string(),line:1,column:1}).collect()};
        let latest=diagnostic("a.rs","latest",&["E0308","E0425"]);
        let BlackChpokAgentEvent::CompilerDiagnostic{codes,locations,..}=latest else{unreachable!()};
        let events=vec![BlackChpokAgentEvent::Read{path:"a.rs".into(),text:"original".into()},
            diagnostic("a.rs","better",&["E0308"]),diagnostic("other.rs","foreign",&["E0425"]),
            diagnostic("a.rs","different",&["E0384"])];
        assert_eq!(blackchpok_better_failed_seed(&events,"a.rs","latest",&codes,&locations),Some("better".into()));
        assert!(blackchpok_better_failed_seed(&events,"a.rs","better",&codes,&locations).is_none());
        assert!(blackchpok_better_failed_seed(&events,"a.rs","latest",&codes,&[]).is_none());
        let mut events=events;events.push(BlackChpokAgentEvent::Read{path:"a.rs".into(),text:"new revision".into()});
        assert!(blackchpok_better_failed_seed(&events,"a.rs","latest",&codes,&locations).is_none());
    }
    #[test]
    fn blackchpok_agent_offline_research_preserves_local_task_and_authority(){
        use std::{io::ErrorKind,sync::{Arc,atomic::AtomicUsize}};
        use crate::blackchpok_public_research::BlackChpokPublicResearch;
        let (_p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let stop=AtomicBool::new(false);
        let calls=Arc::new(AtomicUsize::new(0));
        let mut research=BlackChpokPublicResearch::blackchpok_fixture_failure(calls.clone(),ErrorKind::TimedOut,true);
        for _ in 0..2{
            assert_eq!(agent.blackchpok_collect_public_research(&mut research,&stop),Ok(0));
            assert!(matches!(agent.blackchpok_events(),[BlackChpokAgentEvent::PublicResearchUnavailable]));
        }
        assert_eq!(calls.load(Ordering::Relaxed),1);
        let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Final{text:"local result; no external evidence".into()}]);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        let (_p2,_w2,mut denied)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        for kind in [ErrorKind::TimedOut,ErrorKind::PermissionDenied,ErrorKind::InvalidData]{
            let mut research=BlackChpokPublicResearch::blackchpok_fixture_failure(Arc::new(AtomicUsize::new(0)),kind,false);
            assert_eq!(denied.blackchpok_collect_public_research(&mut research,&stop),
                Err(BlackChpokAgentError::Tool(BlackChpokToolCode::Unavailable)));
            assert!(denied.blackchpok_events().is_empty());
        }
        denied.blackchpok_stop().unwrap();
    }
    #[test]
    fn blackchpok_history_survives_reopen_without_cross_chat_or_effect_authority(){
        let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let stop=AtomicBool::new(false);
        agent.blackchpok_enqueue("child".into(),"chat".into(),"next".into(),false,vec!["job".into()]).unwrap();
        agent.blackchpok_enqueue("foreign".into(),"other".into(),"private".into(),true,vec![]).unwrap();
        let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Final{text:"accepted context".into()}]);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        assert!(agent.blackchpok_start_next("other").unwrap());
        let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Final{text:"foreign secret".into()}]);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        drop(agent.blackchpok_release_queue().unwrap());
        let mut agent=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        agent.blackchpok_enable_history().unwrap();
        assert!(agent.blackchpok_start_next("chat").unwrap());
        assert!(matches!(agent.blackchpok_events(),[BlackChpokAgentEvent::PriorResult{task_id,result,..}]
            if task_id=="job"&&result=="accepted context"));
        let mut model=BlackChpokScript::blackchpok_new(vec![blackchpok_edit()]);
        assert_eq!(agent.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
        assert!(agent.blackchpok_edit_review().is_none());
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert!(agent.blackchpok_release_queue().unwrap().blackchpok_tasks()[1].recovery_required);
    }
    #[test]
    fn blackchpok_resume_scope_retains_queue_and_verified_history(){
        let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let stop=AtomicBool::new(false);
        agent.blackchpok_enqueue("child".into(),"chat".into(),"next".into(),false,vec!["job".into()]).unwrap();
        let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Final{text:"accepted context".into()}]);
        assert!(agent.blackchpok_resume_scope("chat").is_err());
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        let scope=agent.blackchpok_resume_scope("chat").unwrap();
        let queue=agent.blackchpok_release_queue().unwrap();
        let queue=match BlackChpokAgent::blackchpok_from_queue_checked(queue,&w.0,BlackChpokPermissionMode::ReadOnly,Some("other"),Some(&scope)){
            Err((queue,_))=>queue,Ok(_)=>panic!("foreign chat resumed"),
        };
        let queue=match BlackChpokAgent::blackchpok_from_queue_checked(queue,&w.0,BlackChpokPermissionMode::Workspace,Some("chat"),Some(&scope)){
            Err((queue,_))=>queue,Ok(_)=>panic!("permission changed on resume"),
        };
        let foreign=BlackChpokTemp::blackchpok_new();
        let queue=match BlackChpokAgent::blackchpok_from_queue_checked(queue,&foreign.0,BlackChpokPermissionMode::ReadOnly,Some("chat"),Some(&scope)){
            Err((queue,_))=>queue,Ok(_)=>panic!("foreign workspace resumed"),
        };
        assert!(BlackChpokNativeQueue::blackchpok_open_indexed(&p.0).is_err());
        let mut agent=match BlackChpokAgent::blackchpok_from_queue_checked(queue,&w.0,BlackChpokPermissionMode::ReadOnly,Some("chat"),Some(&scope)){
            Ok(agent)=>agent,Err(_)=>panic!("valid resume rejected"),
        };
        agent.blackchpok_enable_history().unwrap();
        assert!(agent.blackchpok_start_next("chat").unwrap());
        assert!(matches!(agent.blackchpok_events(),[BlackChpokAgentEvent::PriorResult{task_id,result,..}]
            if task_id=="job"&&result=="accepted context"));
        let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Final{text:"next result".into()}]);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        assert!(!agent.blackchpok_start_next("chat").unwrap());
        let queue=agent.blackchpok_release_queue().unwrap();
        assert_eq!(queue.blackchpok_task_count(),2);
        assert!(queue.blackchpok_tasks().iter().all(|t|t.status==BlackChpokTaskStatus::Done&&!t.recovery_required));
        // Retaining an old scope must not authorize a replacement directory
        // at the same spelling. Unix identity uses device/inode.
        #[cfg(unix)]{
            let old=w.0.with_extension("blackchpok_old");
            fs::rename(&w.0,&old).unwrap();let old=BlackChpokTemp(old);
            fs::create_dir(&w.0).unwrap();
            match BlackChpokAgent::blackchpok_from_queue_checked(queue,&w.0,BlackChpokPermissionMode::ReadOnly,Some("chat"),Some(&scope)){
                Err((queue,_))=>assert_eq!(queue.blackchpok_task_count(),2),
                Ok(_)=>panic!("replaced workspace resumed"),
            }
            drop(old);
        }
    }
    #[test]
    fn blackchpok_segmented_recall_refills_after_corrupt_top_candidates(){
        let p=BlackChpokTemp::blackchpok_new();
        let w=BlackChpokTemp::blackchpok_new();
        let workspace=w.0.to_str().unwrap().to_owned();
        let mut queue=BlackChpokNativeQueue::blackchpok_open(&p.0).unwrap();
        for i in 0..5{
            queue.blackchpok_enqueue(BlackChpokNewTask{id:format!("history_{i}"),chat_id:"chat".into(),
                workspace:workspace.clone(),goal:"memory token".into(),from_user:true,dependencies:vec![]}).unwrap();
            let t=queue.blackchpok_reserve("chat",&workspace).unwrap().unwrap();
            queue.blackchpok_settle_verified(&t,BlackChpokVerifiedOutcome::Completed,format!("memory result {i}")).unwrap();
            queue.blackchpok_archive_accepted(&t).unwrap();
            if i!=0{
                fs::write(p.0.join(format!("blackchpok_history_{:016x}.v1",t.attempt)),b"corrupt").unwrap();
            }
        }
        queue.blackchpok_enqueue(BlackChpokNewTask{id:"next".into(),chat_id:"chat".into(),workspace,
            goal:"memory token".into(),from_user:true,dependencies:vec!["history_4".into()]}).unwrap();
        let current=queue.blackchpok_tasks().last().unwrap();
        let events=blackchpok_prior_results(&queue,current);
        assert!(matches!(events.as_slice(),[BlackChpokAgentEvent::PriorResult{task_id,goal,result}]
            if task_id=="history_0"&&goal=="memory token"&&result=="memory result 0"));
        assert!(queue.blackchpok_tasks()[..5].iter().all(|t|t.status==BlackChpokTaskStatus::Done));
    }
    #[test]
    fn blackchpok_plan_approval_is_atomic_and_revalidated(){
        for scenario in 0..4{
            let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
            let stop=AtomicBool::new(false);
            let goals=if scenario==3{vec!["same".into(),"same".into()]}
                else{vec!["inspect architecture".into(),"verify behavior".into()]};
            let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Plan{text:"Proposed plan".into(),goals}]);
            let step=agent.blackchpok_step(&mut model,128,&stop).unwrap();
            if scenario==3{
                assert_eq!(step,BlackChpokAgentStep::BlackChpokObservation);
                assert!(agent.blackchpok_result_review().is_none());
            }else{
                assert_eq!(step,BlackChpokAgentStep::ResultReview);
                assert!(agent.blackchpok_result_review().unwrap().contains("verify behavior"));
                assert_eq!(agent.blackchpok_tasks().len(),1);
                match scenario{
                    0=>{agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
                        assert_eq!(agent.blackchpok_tasks().len(),3);
                        assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
                        assert_eq!(agent.blackchpok_tasks()[1].spec.dependencies,vec!["job".to_owned()]);
                        assert_eq!(agent.blackchpok_tasks()[2].spec.dependencies,
                            vec!["job".to_owned(),agent.blackchpok_tasks()[1].spec.id.clone()]);
                        assert!(agent.blackchpok_start_next("chat").unwrap());
                        assert_eq!(agent.blackchpok_tasks()[1].status,BlackChpokTaskStatus::Active);
                        let mut nested=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Plan{
                            text:"nested".into(),goals:vec!["unbounded recursion".into()]}]);
                        assert_eq!(agent.blackchpok_step(&mut nested,128,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
                        assert!(agent.blackchpok_result_review().is_none());
                    }
                    1=>{stop.store(true,Ordering::Release);
                        assert_eq!(agent.blackchpok_review_result_cancellable(true,&stop),Err(BlackChpokAgentError::Cancelled));}
                    _=>{agent.blackchpok_enqueue_hot_goal("chat","verify behavior".into()).unwrap();
                        assert_eq!(agent.blackchpok_review_result_cancellable(true,&stop),Err(BlackChpokAgentError::Storage));}
                }
            }
            let queue=agent.blackchpok_release_queue().unwrap();
            drop(queue);
            let queue=BlackChpokNativeQueue::blackchpok_open(&p.0).unwrap();
            assert_eq!(queue.blackchpok_tasks().len(),match scenario{0=>3,2=>2,_=>1});
            assert_eq!(queue.blackchpok_tasks()[0].status,if scenario==0{BlackChpokTaskStatus::Done}else{BlackChpokTaskStatus::Paused});
            if scenario!=0{assert!(queue.blackchpok_tasks()[0].recovery_required);}
            assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        }
    }

    #[test]
    fn blackchpok_guardian_planning_requires_host_policy_and_no_prior_effect(){
        for scenario in 0..3{
            let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
            let mut agent=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
            let stop=AtomicBool::new(false);
            if scenario!=0{
                agent.blackchpok_require_compiler(&format!("sha256:{}","a".repeat(64))).unwrap();
            }
            agent.blackchpok_enqueue("job".into(),"chat".into(),"plan fixture".into(),true,vec![]).unwrap();
            assert!(agent.blackchpok_start_next("chat").unwrap());
            if scenario==2{
                // A real durable claim blocks plan settlement even when
                // the host already selected a compiler policy.
                let t=agent.blackchpok_ticket().unwrap();
                let claim=agent.queue.blackchpok_begin_operation(&t,[7;16],[8;16]).unwrap();
                agent.queue.blackchpok_finish_operation(claim,crate::blackchpok_queue::BlackChpokOperationOutcome::ConfirmedNoEffect([9;16])).unwrap();
            }
            let mut model=BlackChpokScript::blackchpok_new(vec![BlackChpokAgentAction::Plan{
                text:"bounded plan".into(),goals:vec!["inspect".into(),"repair".into()]}]);
            let step=agent.blackchpok_step(&mut model,128,&stop).unwrap();
            if scenario==1{
                assert_eq!(step,BlackChpokAgentStep::ResultReview);
                assert_eq!(agent.blackchpok_tasks().len(),1);
                agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
                assert_eq!(agent.blackchpok_tasks().len(),3);
            }else{
                assert_eq!(step,BlackChpokAgentStep::BlackChpokObservation);
                assert_eq!(agent.blackchpok_tasks().len(),1);
            }
        }
    }

    #[test]
    fn blackchpok_bounded_host_cycle_stops_at_each_review_and_hands_back_lease(){
        let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let stop=AtomicBool::new(false);
        let mut model=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),blackchpok_edit(),
            BlackChpokAgentAction::Final{text:"accepted repair".into()}]);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(model.calls,2);
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(model.calls,2);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        agent.blackchpok_review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
        assert_eq!(model.calls,3);
        assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Active);
        agent.blackchpok_review_result_cancellable(true,&stop).unwrap();
        let queue=agent.blackchpok_release_queue().unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert!(BlackChpokNativeQueue::blackchpok_open(&p.0).is_err());
        assert_eq!(queue.blackchpok_tasks()[0].result,"accepted repair");
        assert_eq!(queue.blackchpok_tasks()[0].blackchpok_journal_summary().unwrap().confirmed_effect,1);
        drop(queue);
        let queue=BlackChpokNativeQueue::blackchpok_open(&p.0).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].result,"accepted repair");
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
    }

    #[test]
    fn blackchpok_bounded_host_cycle_fences_errors_limits_and_abandoned_review(){
        for scenario in 0..5{
            let (p,w,mut agent)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
            let stop=AtomicBool::new(false);
            let mut model=BlackChpokScript::blackchpok_new(match scenario{
                0=>vec![blackchpok_read(),BlackChpokAgentAction::Final{text:"not approved".into()}],
                1=>vec![],
                _=>vec![BlackChpokAgentAction::Final{text:"not approved".into()}],
            });
            match scenario{
                0=>assert_eq!(agent.blackchpok_run_to_review(&mut model,100,1,&stop),Err(BlackChpokAgentError::StepLimit)),
                1=>assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Err(BlackChpokAgentError::Model(BlackChpokModelError::Unavailable))),
                2=>{
                    assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview));
                    stop.store(true,Ordering::Release);
                    assert_eq!(agent.blackchpok_review_result_cancellable(true,&stop),Err(BlackChpokAgentError::Cancelled));
                }
                3=>assert_eq!(agent.blackchpok_run_to_review(&mut model,100,8,&stop),Ok(BlackChpokAgentStep::ResultReview)),
                _=>{
                    assert_eq!(agent.blackchpok_run_to_review(&mut model,100,129,&stop),Err(BlackChpokAgentError::InvalidState));
                    assert_eq!(model.calls,0);
                }
            }
            let queue=agent.blackchpok_release_queue().unwrap();
            assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Paused);
            assert!(queue.blackchpok_tasks()[0].recovery_required);
            assert!(queue.blackchpok_tasks()[0].result.is_empty());
            assert!(queue.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
            assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
            drop(queue);
            let mut queue=BlackChpokNativeQueue::blackchpok_open(&p.0).unwrap();
            assert!(queue.blackchpok_tasks()[0].recovery_required);
            assert!(queue.blackchpok_reserve("chat",w.0.to_str().unwrap()).unwrap().is_none());
        }
    }

    #[test]
    fn blackchpok_native_loop_read_review_edit_and_persist_result() {
        let (p,w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),blackchpok_edit(),BlackChpokAgentAction::Final{text:"verified by host".into()}]);
        let stop=AtomicBool::new(false);
        assert_eq!(a.blackchpok_step(&mut m,4096,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
        assert_eq!(m.output,1344);
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(a.blackchpok_edit_review().unwrap().blackchpok_proposed(),b"one\r\nthree\r\n");
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(m.calls,2);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        a.blackchpok_review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::ResultReview));
        assert_eq!(a.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Active);
        a.blackchpok_review_result(true).unwrap();
        drop(a);
        let a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
        assert_eq!(a.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Done);
        assert_eq!(a.blackchpok_tasks()[0].result,"verified by host");
        assert_eq!(a.blackchpok_tasks()[0].blackchpok_journal_summary().unwrap().confirmed_effect,1);
    }
    #[test]
    fn blackchpok_no_read_no_edit_rejection_and_read_only() {
        let (_p,w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_edit(),blackchpok_read(),blackchpok_edit()]);
        let stop=AtomicBool::new(false);
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
        assert_eq!(a.blackchpok_events().last(),Some(&BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::StaleRevision)));
        a.blackchpok_step(&mut m,100,&stop).unwrap();
        a.blackchpok_step(&mut m,100,&stop).unwrap();
        assert_eq!(a.blackchpok_review_edit(false,[0;16],[0;16]),Ok(None));
        assert!(a.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        let (_p,_w,mut a)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),blackchpok_edit()]);
        a.blackchpok_step(&mut m,100,&stop).unwrap();
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::BlackChpokObservation));
        assert_eq!(a.blackchpok_events().last(),Some(&BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::PermissionDenied)));
    }
    #[test]
    fn blackchpok_optional_memory_yields_to_exact_guarded_context(){
        struct BlackChpokAdaptive{measures:usize,calls:usize}
        impl BlackChpokLocalModel for BlackChpokAdaptive{
            fn blackchpok_context_window(&self)->u32{2048}
            fn blackchpok_prompt_tokens(&mut self,p:&BlackChpokAgentPrompt<'_>)->Result<u32,BlackChpokModelError>{
                self.measures+=1;
                assert!(p.events.iter().any(|e|matches!(e,BlackChpokAgentEvent::Read{path,..} if path=="a.rs")));
                Ok(if p.events.iter().any(|e|matches!(e,BlackChpokAgentEvent::PriorResult{..})){2048}else{500})
            }
            fn blackchpok_generate(&mut self,p:&BlackChpokAgentPrompt<'_>,max:u32,_:&AtomicBool)->Result<BlackChpokAgentAction,BlackChpokModelError>{
                self.calls+=1;assert_eq!(max,100);
                assert!(p.events.iter().any(|e|matches!(e,BlackChpokAgentEvent::Read{..})));
                assert!(!p.events.iter().any(|e|matches!(e,BlackChpokAgentEvent::PriorResult{..})));
                Ok(BlackChpokAgentAction::Final{text:"verified".into()})
            }
        }
        let (_p,_w,mut a)=blackchpok_setup(BlackChpokPermissionMode::ReadOnly);
        let stop=AtomicBool::new(false);
        let mut first=BlackChpokScript::blackchpok_new(vec![blackchpok_read()]);
        a.blackchpok_step(&mut first,100,&stop).unwrap();
        a.blackchpok_event(BlackChpokAgentEvent::PriorResult{task_id:"prior".into(),goal:"old".into(),result:"history".into()});
        let mut model=BlackChpokAdaptive{measures:0,calls:0};
        assert_eq!(a.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::ResultReview));
        assert_eq!((model.measures,model.calls),(2,1));
        assert!(a.blackchpok_events().iter().any(|e|matches!(e,BlackChpokAgentEvent::PriorResult{..})));
    }
    #[test]
    fn blackchpok_long_memory_excerpt_is_exact_and_bounded(){
        let result=format!("{} durable_anchor Україна {}","unrelated ".repeat(5000),"tail ".repeat(1000));
        let excerpt=blackchpok_memory_excerpt(&result,"durable_anchor Україна",512).unwrap();
        assert!(excerpt.len()<=512&&excerpt.contains("durable_anchor Україна"));
        let (header,body)=excerpt.split_once('\n').unwrap();
        assert!(header.starts_with("[BlackChpok archived excerpt bytes "));
        assert!(result.contains(body));
        assert_eq!(blackchpok_memory_excerpt("short","query",512).as_deref(),Some("short"));
        assert!(blackchpok_memory_excerpt("a\0b","query",512).is_none());
    }
    #[test]
    fn blackchpok_prompt_measurement_stop_precedes_model_and_context_errors() {
        struct BlackChpokMeasurement<'a> {
            stop: &'a AtomicBool,
            signal: bool,
            result: Result<u32,BlackChpokModelError>,
        }
        impl BlackChpokLocalModel for BlackChpokMeasurement<'_> {
            fn blackchpok_context_window(&self)->u32 { 2048 }
            fn blackchpok_prompt_tokens(&mut self,_:&BlackChpokAgentPrompt<'_>)->Result<u32,BlackChpokModelError> {
                if self.signal { self.stop.store(true,Ordering::Release); }
                self.result
            }
            fn blackchpok_generate(&mut self,_:&BlackChpokAgentPrompt<'_>,_:u32,_:&AtomicBool)->Result<BlackChpokAgentAction,BlackChpokModelError> {
                panic!("measurement failure or cancellation must never generate")
            }
        }
        for (signal,result) in [(true,Ok(2048)),(true,Err(BlackChpokModelError::Unavailable)),
            (false,Err(BlackChpokModelError::Cancelled))] {
            let (p,w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
            let stop=AtomicBool::new(false);
            let mut model=BlackChpokMeasurement{stop:&stop,signal,result};
            assert_eq!(a.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::Stopped));
            assert_eq!(a.blackchpok_phase(),BlackChpokAgentPhase::Fenced);
            assert!(a.blackchpok_tasks()[0].recovery_required);
            assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
            drop(a);
            let a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
            assert_eq!(a.blackchpok_phase(),BlackChpokAgentPhase::Fenced);
        }
        let (_p,_w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let stop=AtomicBool::new(false);
        let mut model=BlackChpokMeasurement{stop:&stop,signal:false,result:Err(BlackChpokModelError::Unavailable)};
        assert_eq!(a.blackchpok_step(&mut model,100,&stop),Err(BlackChpokAgentError::Model(BlackChpokModelError::Unavailable)));
        assert_eq!(a.blackchpok_phase(),BlackChpokAgentPhase::Running);
    }
    #[test]
    fn blackchpok_context_budget_and_stop_do_not_generate_or_requeue() {
        let (p,w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_read()]);
        m.used=2048;
        let stop=AtomicBool::new(false);
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Err(BlackChpokAgentError::ContextFull));
        assert_eq!(m.calls,0);
        stop.store(true,Ordering::Release);
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::Stopped));
        assert_eq!(a.blackchpok_phase(),BlackChpokAgentPhase::Fenced);
        assert!(a.blackchpok_tasks()[0].recovery_required);
        drop(a);
        let a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
        assert_eq!(a.blackchpok_phase(),BlackChpokAgentPhase::Fenced);
    }
    #[test]
    fn blackchpok_intervening_revision_never_overwritten() {
        let (_p,w,mut a)=blackchpok_setup(BlackChpokPermissionMode::Workspace);
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),blackchpok_edit()]);
        let stop=AtomicBool::new(false);
        a.blackchpok_step(&mut m,100,&stop).unwrap();a.blackchpok_step(&mut m,100,&stop).unwrap();
        fs::write(w.0.join("a.rs"),b"external change").unwrap();
        assert_eq!(a.blackchpok_review_edit(true,[1;16],[2;16]),Err(BlackChpokAgentError::Tool(BlackChpokToolCode::StaleRevision)));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"external change");
        assert!(a.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
    }
    #[test]
    fn blackchpok_existing_queue_and_bounded_events(){
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        let queue=BlackChpokNativeQueue::blackchpok_open(&p.0).unwrap();
        let mut agent=BlackChpokAgent::blackchpok_from_queue(queue,&w.0,BlackChpokPermissionMode::ReadOnly).unwrap();
        agent.blackchpok_enqueue("job".into(),"chat".into(),"inspect".into(),true,vec![]).unwrap();
        assert!(agent.blackchpok_start_next("chat").unwrap());
        assert!(BlackChpokNativeQueue::blackchpok_open(&p.0).is_err());
        for _ in 0..128{agent.blackchpok_event(BlackChpokAgentEvent::ToolRejected(BlackChpokToolCode::InvalidArguments));}
        let mut model=BlackChpokScript::blackchpok_new(vec![]);
        assert_eq!(agent.blackchpok_step(&mut model,100,&AtomicBool::new(false)),Err(BlackChpokAgentError::ContextFull));
        assert_eq!(model.calls,0);
    }
    #[test]
    fn blackchpok_guardian_driver_fences_budget_and_unadmitted_compiler(){
        use crate::blackchpok_verification_compiler::BlackChpokTestCompiler;
        for scenario in 0..4{
            let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
            fs::write(w.0.join("a.rs"),b"fn f() {}").unwrap();
            let profile=format!("sha256:{}","a".repeat(64));
            let mut agent=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
            if scenario!=3{agent.blackchpok_require_compiler(&profile).unwrap();}
            agent.blackchpok_enqueue("job".into(),"chat".into(),"edit".into(),true,vec![]).unwrap();
            assert!(agent.blackchpok_start_next("chat").unwrap());
            let edit=||BlackChpokAgentAction::EditExact{path:"a.rs".into(),old:"f()".into(),new:"g()".into(),replace_all:false};
            let mut model=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),edit(),edit()]);
            let mut backend=BlackChpokTestCompiler{
                profile:if scenario==2{format!("sha256:{}","b".repeat(64))}else{profile},
                failed:scenario==0,calls:0,uncertain:scenario==1,
            };
            let stop=AtomicBool::new(false);
            let result=agent.blackchpok_run_guardian_to_review(&mut model,&mut backend,100,2,&stop);
            match scenario{
                0=>{
                    assert_eq!(result,Err(BlackChpokAgentError::StepLimit));
                    assert_eq!(backend.calls,1);
                    assert_eq!(model.calls,2);
                    assert!(matches!(agent.blackchpok_events().last(),Some(BlackChpokAgentEvent::CompilerDiagnostic{..})));
                }
                1=>{
                    assert_eq!(result,Err(BlackChpokAgentError::Storage));
                    assert_eq!(backend.calls,1);
                }
                _=>{
                    assert_eq!(result,Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied)));
                    assert_eq!(backend.calls,0);
                    assert_eq!(model.calls,0);
                }
            }
            assert!(agent.blackchpok_edit_review().is_none());
            let queue=agent.blackchpok_release_queue().unwrap();
            assert_eq!(queue.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Paused);
            assert!(queue.blackchpok_tasks()[0].recovery_required);
            assert!(queue.blackchpok_tasks()[0].blackchpok_receipts().unwrap().is_empty());
            assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"fn f() {}");
        }
    }
    #[test]
    fn blackchpok_compiler_policy_fences_publish_and_returns_repair(){
        use crate::blackchpok_verification_compiler::{BlackChpokTestCompiler,BlackChpokCompilerState};
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        fs::write(w.0.join("a.rs"),b"fn f() {}").unwrap();
        let profile=format!("sha256:{}","a".repeat(64));
        let mut a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
        a.blackchpok_require_compiler(&profile).unwrap();
        a.blackchpok_enqueue("job".into(),"chat".into(),"edit".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("chat").unwrap();
        let edit=||BlackChpokAgentAction::EditExact{path:"a.rs".into(),old:"f()".into(),new:"g()".into(),replace_all:false};
        let mut m=BlackChpokScript::blackchpok_new(vec![blackchpok_read(),edit(),edit()]);
        let stop=AtomicBool::new(false);
        a.blackchpok_step(&mut m,100,&stop).unwrap();
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(a.blackchpok_review_edit(true,[1;16],[2;16]),Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied)));
        let mut backend=BlackChpokTestCompiler{profile,failed:true,calls:0,uncertain:false};
        assert_eq!(a.blackchpok_verify_edit(&mut backend,&stop),Ok(BlackChpokCompilerState::Failed));
        assert!(matches!(a.blackchpok_events().last(),Some(BlackChpokAgentEvent::CompilerDiagnostic{..})));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"fn f() {}");
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::EditReview));
        backend.failed=false;
        assert_eq!(a.blackchpok_verify_edit(&mut backend,&stop),Ok(BlackChpokCompilerState::Compiled));
        assert!(a.blackchpok_edit_review().unwrap().blackchpok_compiler_verified());
        a.blackchpok_review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"fn g() {}");
        assert_eq!(backend.calls,2);
    }
    #[test]
    fn blackchpok_failed_reverification_revokes_compiler_receipt_and_case_alias(){
        use crate::blackchpok_verification_compiler::{BlackChpokTestCompiler,BlackChpokCompilerState};
        let p=BlackChpokTemp::blackchpok_new();let w=BlackChpokTemp::blackchpok_new();
        fs::write(w.0.join("A.RS"),b"fn f() {}").unwrap();
        let profile=format!("sha256:{}","a".repeat(64));
        let mut a=BlackChpokAgent::blackchpok_open(&p.0,&w.0,BlackChpokPermissionMode::Workspace).unwrap();
        a.blackchpok_require_compiler(&profile).unwrap();
        a.blackchpok_enqueue("job".into(),"chat".into(),"edit".into(),true,vec![]).unwrap();
        a.blackchpok_start_next("chat").unwrap();
        let mut m=BlackChpokScript::blackchpok_new(vec![
            BlackChpokAgentAction::Read{path:"A.RS".into()},
            BlackChpokAgentAction::EditExact{path:"A.RS".into(),old:"f()".into(),new:"g()".into(),replace_all:false}
        ]);
        let stop=AtomicBool::new(false);
        a.blackchpok_step(&mut m,100,&stop).unwrap();
        assert_eq!(a.blackchpok_step(&mut m,100,&stop),Ok(BlackChpokAgentStep::EditReview));
        assert_eq!(a.blackchpok_review_edit(true,[1;16],[2;16]),Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied)));
        let mut backend=BlackChpokTestCompiler{profile:profile.clone(),failed:false,calls:0,uncertain:false};
        assert_eq!(a.blackchpok_verify_edit(&mut backend,&stop),Ok(BlackChpokCompilerState::Compiled));
        backend.profile=format!("sha256:{}","b".repeat(64));
        assert_eq!(a.blackchpok_verify_edit(&mut backend,&stop),Err(BlackChpokAgentError::Tool(BlackChpokToolCode::Unavailable)));
        assert!(!a.blackchpok_edit_review().unwrap().blackchpok_compiler_verified());
        assert_eq!(a.blackchpok_review_edit(true,[1;16],[2;16]),Err(BlackChpokAgentError::Tool(BlackChpokToolCode::PermissionDenied)));
        assert_eq!(fs::read(w.0.join("A.RS")).unwrap(),b"fn f() {}");
        assert_eq!(backend.calls,1);
        backend.profile=profile;
        assert_eq!(a.blackchpok_verify_edit(&mut backend,&stop),Ok(BlackChpokCompilerState::Compiled));
        a.blackchpok_review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(fs::read(w.0.join("A.RS")).unwrap(),b"fn g() {}");
    }
}
