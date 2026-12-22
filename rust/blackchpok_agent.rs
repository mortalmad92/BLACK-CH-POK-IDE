//! Shared native agent orchestration; no Python, UI, network or model loader.
//! A trusted local model adapter must implement exact prompt measurement and
//! generation. Model actions are proposals, never host grants or receipts.
#![forbid(unsafe_code)]

use crate::{context_policy::bounded_output_tokens,
    blackchpok_verification::{WorkspaceTools, PermissionMode, Request, Observation, Edit, ReviewedEdit,
        ToolCode, Entry, EditReceipt},
    blackchpok_queue::{NativeQueue, Ticket, NewTask, VerifiedOutcome, OperationId, BlackchpokPendingRevision},
    autonomous_policy::TaskStatus};
use std::{path::Path, sync::{atomic::{AtomicBool, Ordering},mpsc}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Read { path: String, text: String },
    Directory { path: String, entries: Vec<(String, bool)> },
    EditProposed { path: String },
    EditApplied { path: String },
    EditRejected { path: String },
    ToolRejected(ToolCode),
    Retrieved { hits: Vec<crate::blackchpok_rag::Hit> },
}

/// Deliberately no role strings, raw commands, network calls, nested tools,
/// operation identifiers or arbitrary model-authored before-file bytes.
pub enum Action {
    Read { path: String },
    List { path: String },
    EditExact { path: String, old: String, new: String, replace_all: bool },
    EditLines { path: String, start: usize, end: usize, replacement: String },
    Final { text: String },
}

pub struct Prompt<'a> {
    pub goal: &'a str,
    pub events: &'a [Event],
    pub mode: PermissionMode,
}

/// Trusted native adapter only. Count the exact same serialized messages,
/// template and schemas used by generate. File observations are untrusted
/// data; never promote them to system messages or transfer to cloud APIs.
/// The implementation must honor cancellation and the output token budget.
/// The core does not claim to interrupt a noncooperative blocking adapter.
pub trait LocalModel {
    fn context_window(&self) -> u32;
    fn prompt_tokens(&mut self, prompt: &Prompt<'_>) -> Result<u32, ModelError>;
    fn generate(&mut self, prompt: &Prompt<'_>, max_tokens: u32,
                stop: &AtomicBool) -> Result<Action, ModelError>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError { Unavailable, InvalidResponse, Cancelled, ContextUnavailable }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Idle, Running, AwaitingEditReview, AwaitingResultReview, Fenced }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Idle, Observation, EditReview, ResultReview, Stopped }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentError {
    InvalidState, Storage, Tool(ToolCode), Model(ModelError), ContextFull, Cancelled,
}

/// Trusted controller request. The active target includes its exact dispatch
/// identity, not merely a goal string that could recur in a later task.
#[derive(Clone,Debug)]
pub struct BlackchpokActiveRevision {
    pub ticket:Ticket,
    pub expected:String,
    pub revised:String,
}
#[derive(Clone,Debug)]
pub struct BlackchpokCorrectionRequest {
    pub id:String,
    pub chat:String,
    pub goal:String,
    pub revisions:Vec<BlackchpokPendingRevision>,
    pub active:Option<BlackchpokActiveRevision>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokCorrectionSendError { Full, Closed, Invalid }
const BLACKCHPOK_CORRECTION_CAPACITY:usize=16;
type BlackchpokCorrectionEnvelope=(BlackchpokCorrectionRequest,mpsc::SyncSender<Result<(),AgentError>>);
#[derive(Clone)]
pub struct BlackchpokCorrectionSender(mpsc::SyncSender<BlackchpokCorrectionEnvelope>);
pub struct BlackchpokCorrectionInbox(mpsc::Receiver<BlackchpokCorrectionEnvelope>);

/// Transport only: a successful send is NOT a durable acknowledgement.
/// The sole queue writer commits at a safe agent boundary and then replies.
/// The model does not receive either endpoint. No extra inference worker.
pub fn blackchpok_correction_channel()->(BlackchpokCorrectionSender,BlackchpokCorrectionInbox){
    let (tx,rx)=mpsc::sync_channel(BLACKCHPOK_CORRECTION_CAPACITY);
    (BlackchpokCorrectionSender(tx),BlackchpokCorrectionInbox(rx))
}
impl BlackchpokCorrectionSender {
    pub fn blackchpok_try_submit(&self,request:&BlackchpokCorrectionRequest)
        ->Result<mpsc::Receiver<Result<(),AgentError>>,BlackchpokCorrectionSendError>{
        // Bound memory before cloning request into the transport.
        let mut bytes=request.id.len().saturating_add(request.chat.len()).saturating_add(request.goal.len());
        if request.revisions.len()>256{return Err(BlackchpokCorrectionSendError::Invalid);}
        for revision in &request.revisions {
            bytes=bytes.saturating_add(revision.id.len()).saturating_add(revision.expected_goal.len())
                .saturating_add(revision.revised_goal.len());
        }
        if let Some(active)=&request.active{
            bytes=bytes.saturating_add(active.ticket.id.len()).saturating_add(active.ticket.chat_id.len())
                .saturating_add(active.ticket.workspace.len()).saturating_add(active.expected.len()).saturating_add(active.revised.len());
        }
        if bytes>1024*1024||request.id.trim().is_empty()||request.chat.trim().is_empty()||request.goal.trim().is_empty(){
            return Err(BlackchpokCorrectionSendError::Invalid);
        }
        let (ack,receipt)=mpsc::sync_channel(1);
        self.0.try_send((request.clone(),ack)).map_err(|e|match e{
            mpsc::TrySendError::Full(_)=>BlackchpokCorrectionSendError::Full,
            mpsc::TrySendError::Disconnected(_)=>BlackchpokCorrectionSendError::Closed,
        })?;
        Ok(receipt)
    }
}

/// Decisions of an independent trusted host reviewer, never model actions.
/// Defer preserves the proposal for required consent or unavailable evidence.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokEditVerdict {
    Defer, Reject, Approve { id:OperationId, binding:OperationId },
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokResultVerdict { Defer, Reject, Verified }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BlackchpokDriveOutcome {
    NoReady, ReviewDeferred, Yielded, Stopped,
}

struct Active {
    ticket: Ticket,
    goal: String,
    events: Vec<Event>,
    // Reuse only the last guarded read, never model-supplied preimage bytes.
    last_read: Option<(String, Vec<u8>)>,
}
pub struct Agent {
    queue: NativeQueue,
    tools: WorkspaceTools,
    phase: Phase,
    active: Option<Active>,
    review: Option<ReviewedEdit>,
    final_text: Option<String>,
}

impl Agent {
    /// Profile must be trusted private storage separate from the workspace.
    /// The host supplies policy and root; the model cannot change either.
    pub fn open(profile: &Path, workspace: &Path, mode: PermissionMode) -> Result<Self, AgentError> {
        let tools = WorkspaceTools::new(workspace, mode).map_err(AgentError::Tool)?;
        let root = std::fs::canonicalize(profile).map_err(|_| AgentError::Storage)?;
        if root.starts_with(tools.workspace()) || tools.workspace().starts_with(&root) {
            return Err(AgentError::Tool(ToolCode::PermissionDenied));
        }
        let queue = NativeQueue::open(&root).map_err(|_| AgentError::Storage)?;
        let phase = if queue.paused() || queue.tasks().iter().any(|t| t.recovery_required) {
            Phase::Fenced
        } else { Phase::Idle };
        Ok(Self { queue, tools, phase, active: None, review: None, final_text: None })
    }
    pub fn phase(&self) -> Phase { self.phase }
    pub fn tasks(&self) -> &[crate::blackchpok_queue::Task] { self.queue.tasks() }
    pub fn events(&self) -> &[Event] {
        self.active.as_ref().map(|a| a.events.as_slice()).unwrap_or(&[])
    }
    pub fn edit_review(&self) -> Option<&ReviewedEdit> { self.review.as_ref() }
    pub fn result_review(&self) -> Option<&str> { self.final_text.as_deref() }

    pub fn enqueue(&mut self, id: String, chat: String, goal: String, from_user: bool,
                   dependencies: Vec<String>) -> Result<(), AgentError> {
        let workspace = self.tools.workspace().to_str().ok_or(AgentError::InvalidState)?.to_owned();
        self.queue.enqueue(NewTask { id, chat_id: chat, workspace, goal, from_user, dependencies })
            .map_err(|_| AgentError::Storage)
    }

    /// Trusted host admission at an agent step boundary. Persist the user
    /// correction before acknowledging it. Do not cancel the active task,
    /// mutate its proposal or grant effects. Actual concurrent delivery
    /// during a blocking inference belongs to the runtime/UI adapter.
    pub fn blackchpok_admit_correction(&mut self,id:String,chat:String,goal:String,
        revisions:&[BlackchpokPendingRevision])->Result<(),AgentError>{
        if self.phase==Phase::Fenced || self.active.as_ref().is_some_and(|a|a.ticket.chat_id!=chat){
            return Err(AgentError::InvalidState);
        }
        let workspace=self.tools.workspace().to_str().ok_or(AgentError::InvalidState)?.to_owned();
        self.queue.blackchpok_admit_correction(NewTask{id,chat_id:chat,workspace,goal,
            from_user:true,dependencies:vec![]},revisions).map_err(|_|AgentError::Storage)
    }

    /// Trusted host explicitly targets the current goal, not a guessed
    /// interpretation of a chat message. Atomically preserve the correction
    /// and revise its active/pending plan before acknowledging it. An old
    /// uncommitted review cannot be applied under the new intent.
    /// Completed edits and their evidence remain intact. The host still
    /// needs a nonblocking ingress adapter during model generation.
    pub fn blackchpok_revise_active_goal(&mut self,id:String,chat:String,correction:String,
        expected:&str,revised:&str,revisions:&[BlackchpokPendingRevision])->Result<(),AgentError>{
        if !matches!(self.phase,Phase::Running|Phase::AwaitingEditReview|Phase::AwaitingResultReview){
            return Err(AgentError::InvalidState);
        }
        let ticket=self.blackchpok_ensure_live()?;
        if ticket.chat_id!=chat||self.active.as_ref().is_none_or(|a|a.goal!=expected){
            return Err(AgentError::InvalidState);
        }
        let workspace=self.tools.workspace().to_str().ok_or(AgentError::InvalidState)?.to_owned();
        self.queue.blackchpok_revise_active_goal(&ticket,expected,revised,
            NewTask{id,chat_id:chat,workspace,goal:correction,from_user:true,dependencies:vec![]},revisions)
            .map_err(|_|AgentError::Storage)?;
        let active=self.active.as_mut().ok_or(AgentError::InvalidState)?;
        active.goal=revised.to_owned();
        active.last_read=None;
        if let Some(review)=self.review.take(){
            active.events.push(Event::EditRejected{path:review.path().to_owned()});
        }
        if self.final_text.take().is_some(){
            active.events.push(Event::ToolRejected(ToolCode::StaleRevision));
        }
        self.phase=Phase::Running;
        Ok(())
    }

    /// Trusted host uses this identity when explicitly targeting an active
    /// task. A queued request cannot be applied to a different attempt.
    pub fn blackchpok_active_ticket(&self)->Option<Ticket>{
        self.active.as_ref().map(|a|a.ticket.clone())
    }

    /// Drain a bounded number of messages on the sole queue owner. The host
    /// also calls this before reviewing a pending edit/result. Accepted
    /// active revisions invalidate the prompt that was already dispatched.
    /// Stop does not consume pending messages; no success ack is fabricated.
    pub fn blackchpok_drain_corrections(&mut self,inbox:&BlackchpokCorrectionInbox,stop:&AtomicBool)
        ->Result<bool,AgentError>{
        let mut revised=false;
        for _ in 0..BLACKCHPOK_CORRECTION_CAPACITY{
            if stop.load(Ordering::Acquire){break;}
            let Ok((request,ack))=inbox.0.try_recv()else{break;};
            let BlackchpokCorrectionRequest{id,chat,goal,revisions,active}=request;
            let targets_active=active.is_some();
            let result=if let Some(active)=active{
                if self.blackchpok_active_ticket().as_ref()!=Some(&active.ticket){
                    Err(AgentError::InvalidState)
                }else{
                    self.blackchpok_revise_active_goal(id,chat,goal,&active.expected,&active.revised,&revisions)
                }
            }else{
                self.blackchpok_admit_correction(id,chat,goal,&revisions)
            };
            revised|=targets_active&&result.is_ok();
            // Even if the UI dropped its receiver, a durable correction
            // remains admitted; no rollback or duplicate replay.
            let _=ack.try_send(result);
            if self.queue.storage_fault()||self.phase==Phase::Fenced{
                self.phase=Phase::Fenced;
                self.review=None;self.final_text=None;
                return Err(AgentError::Storage);
            }
        }
        Ok(revised)
    }

    pub fn start_next(&mut self, chat: &str) -> Result<bool, AgentError> {
        if self.phase != Phase::Idle { return Err(AgentError::InvalidState); }
        let workspace = self.tools.workspace().to_str().ok_or(AgentError::InvalidState)?;
        let Some(ticket) = self.queue.reserve(chat, workspace).map_err(|_| AgentError::Storage)? else {
            return Ok(false);
        };
        let goal = self.queue.tasks().iter().find(|t| t.spec.id == ticket.id)
            .ok_or(AgentError::Storage)?.spec.goal.clone();
        self.active = Some(Active { ticket, goal, events: Vec::new(), last_read: None });
        self.phase = Phase::Running;
        Ok(true)
    }

    fn blackchpok_event(&mut self, event: Event) {
        if let Some(a) = self.active.as_mut() { a.events.push(event); }
    }

    fn blackchpok_ticket(&self) -> Result<Ticket, AgentError> {
        self.active.as_ref().map(|a| a.ticket.clone()).ok_or(AgentError::InvalidState)
    }

    fn blackchpok_ensure_live(&mut self) -> Result<Ticket, AgentError> {
        let ticket = self.blackchpok_ticket()?;
        let root = self.tools.workspace().to_str().ok_or(AgentError::InvalidState)?;
        if self.queue.authorize_read_scope(&ticket, root).is_err() {
            self.phase = Phase::Fenced;
            self.review = None;
            self.final_text = None;
            return Err(AgentError::Storage);
        }
        Ok(ticket)
    }

    /// Trusted host can index a guarded source for this active chat. No
    /// model-controlled paths outside the same Guardian boundary.
    pub fn index_context(&mut self, index: &mut crate::blackchpok_rag::Index,
                         path: &str, embedder: &mut impl crate::blackchpok_rag::LocalEmbedder)
        -> Result<(), crate::blackchpok_rag::RagError>
    {
        if self.phase != Phase::Running { return Err(crate::blackchpok_rag::RagError::Scope); }
        let ticket = self.blackchpok_ensure_live().map_err(|_| crate::blackchpok_rag::RagError::Scope)?;
        index.index_file(&self.tools, &self.queue, &ticket, path, embedder)
    }

    /// Adds current, local, same-model source excerpts as untrusted context.
    /// Historical observations never grant edit authority.
    pub fn retrieve_context(&mut self, index: &crate::blackchpok_rag::Index, query: &str,
                            top_k: usize, embedder: &mut impl crate::blackchpok_rag::LocalEmbedder)
        -> Result<usize, crate::blackchpok_rag::RagError>
    {
        if self.phase != Phase::Running { return Err(crate::blackchpok_rag::RagError::Scope); }
        let ticket = self.blackchpok_ensure_live().map_err(|_| crate::blackchpok_rag::RagError::Scope)?;
        let hits = index.search(&self.tools, &self.queue, &ticket, query, top_k, embedder)?;
        let count = hits.len();
        if count != 0 { self.blackchpok_event(Event::Retrieved { hits }); }
        Ok(count)
    }

    /// One foreground step; no sleeps, hidden retries, tool execution while
    /// waiting for approval, or automatic final acceptance. A context/model
    /// failure leaves the task active for host intervention or explicit stop.
    pub fn step(&mut self, model: &mut impl LocalModel, requested_tokens: u32,
                stop: &AtomicBool) -> Result<Step, AgentError> {
        self.blackchpok_step_with_inbox(model,requested_tokens,stop,None)
    }

    /// The UI can submit corrections while the blocking model is working.
    /// Drain after inference BEFORE interpreting its action. Never cancel
    /// the model merely because new intent arrived; stale uncommitted output
    /// is not authorized under the changed goal.
    pub fn blackchpok_step_with_inbox(&mut self,model:&mut impl LocalModel,requested_tokens:u32,
        stop:&AtomicBool,inbox:Option<&BlackchpokCorrectionInbox>)->Result<Step,AgentError>{
        if let Some(inbox)=inbox{
            if !stop.load(Ordering::Acquire){self.blackchpok_drain_corrections(inbox,stop)?;}
        }
        if self.phase == Phase::Idle { return Ok(Step::Idle); }
        if stop.load(Ordering::Acquire) && matches!(self.phase,
            Phase::Running | Phase::AwaitingEditReview | Phase::AwaitingResultReview) {
            self.stop()?;
            return Ok(Step::Stopped);
        }
        match self.phase {
            Phase::AwaitingEditReview => return Ok(Step::EditReview),
            Phase::AwaitingResultReview => return Ok(Step::ResultReview),
            Phase::Fenced => return Err(AgentError::InvalidState),
            Phase::Running => (),
            Phase::Idle => return Ok(Step::Idle),
        }
        let ticket = self.blackchpok_ensure_live()?;
        let a = self.active.as_ref().ok_or(AgentError::InvalidState)?;
        let prompt = Prompt { goal: &a.goal, events: &a.events, mode: self.tools.mode() };
        let window = model.context_window();
        let used = model.prompt_tokens(&prompt).map_err(AgentError::Model)?;
        let output = bounded_output_tokens(window, used, requested_tokens, None)
            .map_err(|_| AgentError::ContextFull)?;
        if stop.load(Ordering::Acquire) { self.stop()?; return Ok(Step::Stopped); }
        let generated = model.generate(&prompt, output, stop);
        if stop.load(Ordering::Acquire) || matches!(&generated, Err(ModelError::Cancelled)) {
            self.stop()?;
            return Ok(Step::Stopped);
        }
        let revised=if let Some(inbox)=inbox{self.blackchpok_drain_corrections(inbox,stop)?}else{false};
        if stop.load(Ordering::Acquire){self.stop()?;return Ok(Step::Stopped);}
        let action = generated.map_err(AgentError::Model)?;
        self.blackchpok_ensure_live()?;
        if revised{
            self.blackchpok_event(Event::ToolRejected(ToolCode::StaleRevision));
            return Ok(Step::Observation);
        }
        match action {
            Action::Read { path } => {
                if let Some(a) = self.active.as_mut() { a.last_read = None; }
                match self.tools.execute_for_task(&self.queue, &ticket, Request::ReadFile { path: &path }) {
                    Ok(Observation::File { bytes }) => match String::from_utf8(bytes) {
                        Ok(text) if !text.contains('\0') => {
                            self.active.as_mut().unwrap().last_read = Some((path.clone(), text.as_bytes().to_vec()));
                            self.blackchpok_event(Event::Read { path, text });
                        }
                        _ => self.blackchpok_event(Event::ToolRejected(ToolCode::InvalidArguments)),
                    },
                    Err(e) => self.blackchpok_event(Event::ToolRejected(e)),
                    _ => return Err(AgentError::InvalidState),
                }
            }
            Action::List { path } => {
                match self.tools.execute_for_task(&self.queue, &ticket, Request::ListDir { path: &path }) {
                    Ok(Observation::Directory { entries }) => {
                        self.blackchpok_event(Event::Directory { path, entries: blackchpok_directory(entries) });
                    }
                    Err(e) => self.blackchpok_event(Event::ToolRejected(e)),
                    _ => return Err(AgentError::InvalidState),
                }
            }
            Action::EditExact { path, old, new, replace_all } => {
                return self.blackchpok_propose(&ticket, &path, Edit::Exact { old: &old, new: &new, replace_all });
            }
            Action::EditLines { path, start, end, replacement } => {
                return self.blackchpok_propose(&ticket, &path, Edit::Lines { start, end, replacement: &replacement });
            }
            Action::Final { text } => {
                // Queue's result storage is bounded. Never silently truncate
                // a model reply or let it directly mark the task done.
                if text.trim().is_empty() || text.len() > 1024 * 1024 {
                    self.blackchpok_event(Event::ToolRejected(ToolCode::InvalidArguments));
                } else {
                    self.final_text = Some(text);
                    self.phase = Phase::AwaitingResultReview;
                    return Ok(Step::ResultReview);
                }
            }
        }
        Ok(Step::Observation)
    }

    /// Drive the existing agent across task boundaries without conversational
    /// prompts. A bounded slice gives the runtime a scheduling opportunity;
    /// Yielded is neither completion nor a request for user input. The host
    /// can immediately schedule another slice. NoReady is not proof that the
    /// product is complete: prerequisites or unverified work may remain.
    /// Review callbacks are independent trusted host policy, not the model.
    pub fn blackchpok_drive_slice(&mut self,chat:&str,model:&mut impl LocalModel,
        requested_tokens:u32,max_steps:usize,stop:&AtomicBool,
        inbox:Option<&BlackchpokCorrectionInbox>,
        mut edit_verdict:impl FnMut(&Ticket,&ReviewedEdit)->BlackchpokEditVerdict,
        mut result_verdict:impl FnMut(&Ticket,&str,&str)->BlackchpokResultVerdict)
        ->Result<BlackchpokDriveOutcome,AgentError>{
        use BlackchpokDriveOutcome as O;
        if chat.trim().is_empty()||max_steps==0||max_steps>256||requested_tokens==0{
            return Err(AgentError::InvalidState);
        }
        for _ in 0..max_steps {
            if stop.load(Ordering::Acquire){
                if !matches!(self.phase,Phase::Idle|Phase::Fenced){self.stop()?;}
                return Ok(O::Stopped);
            }
            if self.phase==Phase::Fenced{return Err(AgentError::InvalidState);}
            if self.active.as_ref().is_some_and(|a|a.ticket.chat_id!=chat){
                return Err(AgentError::InvalidState);
            }
            if let Some(inbox)=inbox{self.blackchpok_drain_corrections(inbox,stop)?;}
            if stop.load(Ordering::Acquire){
                if self.phase!=Phase::Idle{self.stop()?;}
                return Ok(O::Stopped);
            }
            if self.phase==Phase::Idle&&!self.start_next(chat)?{return Ok(O::NoReady);}
            let step=self.blackchpok_step_with_inbox(model,requested_tokens,stop,inbox)?;
            match step {
                Step::Stopped=>return Ok(O::Stopped),
                Step::Idle=>return Ok(O::NoReady),
                Step::Observation=>continue,
                Step::EditReview|Step::ResultReview=>(),
            }
            let ticket=self.blackchpok_ensure_live()?;
            // A reviewer may take time or receive new user intent. Obtain a
            // verdict only for this exact proposal, then drain corrections
            // before consuming it. An active revision invalidates the verdict.
            let edit=if step==Step::EditReview{
                Some(edit_verdict(&ticket,self.edit_review().ok_or(AgentError::InvalidState)?))
            }else{None};
            let result=if step==Step::ResultReview{
                let goal=&self.active.as_ref().ok_or(AgentError::InvalidState)?.goal;
                Some(result_verdict(&ticket,goal,self.result_review().ok_or(AgentError::InvalidState)?))
            }else{None};
            if stop.load(Ordering::Acquire){self.stop()?;return Ok(O::Stopped);}
            if let Some(inbox)=inbox{
                if self.blackchpok_drain_corrections(inbox,stop)?{continue;}
            }
            if stop.load(Ordering::Acquire){self.stop()?;return Ok(O::Stopped);}
            self.blackchpok_ensure_live()?;
            if let Some(verdict)=edit{
                match verdict{
                    BlackchpokEditVerdict::Defer=>return Ok(O::ReviewDeferred),
                    BlackchpokEditVerdict::Reject=>{self.review_edit(false,[0;16],[0;16])?;},
                    BlackchpokEditVerdict::Approve{id,binding}=>{self.review_edit(true,id,binding)?;},
                }
            }
            if let Some(verdict)=result{
                match verdict{
                    BlackchpokResultVerdict::Defer=>return Ok(O::ReviewDeferred),
                    BlackchpokResultVerdict::Reject=>self.review_result(false)?,
                    BlackchpokResultVerdict::Verified=>self.review_result(true)?,
                }
            }
        }
        Ok(O::Yielded)
    }

    fn blackchpok_propose(&mut self, ticket: &Ticket, path: &str, edit: Edit<'_>) -> Result<Step, AgentError> {
        let Some((read_path, bytes)) = self.active.as_ref().and_then(|a| a.last_read.as_ref()) else {
            self.blackchpok_event(Event::ToolRejected(ToolCode::StaleRevision)); return Ok(Step::Observation);
        };
        if read_path != path {
            self.blackchpok_event(Event::ToolRejected(ToolCode::StaleRevision)); return Ok(Step::Observation);
        }
        match self.tools.prepare_reviewed_edit(&self.queue, ticket, path, bytes, edit) {
            Ok(review) => {
                self.review = Some(review);
                self.blackchpok_event(Event::EditProposed { path: path.to_owned() });
                self.phase = Phase::AwaitingEditReview;
                Ok(Step::EditReview)
            }
            Err(e) => { self.blackchpok_event(Event::ToolRejected(e)); Ok(Step::Observation) }
        }
    }

    /// Trusted UI/host decision. IDs must be allocated by the host, not
    /// supplied by model output. A rejected review never claims an effect.
    pub fn review_edit(&mut self, approve: bool, id: OperationId, binding: OperationId)
        -> Result<Option<EditReceipt>, AgentError>
    {
        if self.phase != Phase::AwaitingEditReview { return Err(AgentError::InvalidState); }
        self.blackchpok_ensure_live()?;
        let review = self.review.take().ok_or(AgentError::InvalidState)?;
        let path = review.path().to_owned();
        self.active.as_mut().unwrap().last_read = None;
        if !approve {
            self.blackchpok_event(Event::EditRejected { path });
            self.phase = Phase::Running;
            return Ok(None);
        }
        match self.tools.commit_reviewed_edit(&mut self.queue, review, id, binding) {
            Ok(receipt) => {
                self.blackchpok_event(Event::EditApplied { path });
                self.phase = Phase::Running;
                Ok(Some(receipt))
            }
            Err(e) => {
                self.blackchpok_event(Event::ToolRejected(e));
                let ticket = self.blackchpok_ticket()?;
                if e == ToolCode::UncertainEffect || self.queue.storage_fault()
                    || self.queue.tasks().iter().any(|t| t.recovery_required) {
                    self.phase = Phase::Fenced;
                } else {
                    self.phase = Phase::Running;
                    self.blackchpok_ensure_live()?;
                }
                let _ = ticket;
                Err(AgentError::Tool(e))
            }
        }
    }

    /// Host independently verifies the task outcome. Rejecting a final
    /// proposal returns control to the model, without marking completion.
    pub fn review_result(&mut self, accept: bool) -> Result<(), AgentError> {
        if self.phase != Phase::AwaitingResultReview { return Err(AgentError::InvalidState); }
        let ticket = self.blackchpok_ensure_live()?;
        if !accept {
            self.final_text = None;
            self.blackchpok_event(Event::ToolRejected(ToolCode::InvalidArguments));
            self.phase = Phase::Running;
            return Ok(());
        }
        let text = self.final_text.as_ref().ok_or(AgentError::InvalidState)?.clone();
        if self.queue.settle_verified(&ticket, VerifiedOutcome::Completed, text).is_err() {
            self.phase = Phase::Fenced;
            return Err(AgentError::Storage);
        }
        self.final_text = None;
        self.active = None;
        self.phase = Phase::Idle;
        Ok(())
    }

    /// Explicit stop preserves uncertain work, never auto-requeues it.
    pub fn stop(&mut self) -> Result<(), AgentError> {
        if self.phase == Phase::Idle { return Ok(()); }
        let ticket = self.blackchpok_ticket()?;
        self.review = None;
        self.final_text = None;
        self.phase = Phase::Fenced;
        if self.queue.tasks().iter().any(|t| t.spec.id == ticket.id && t.status == TaskStatus::Active) {
            self.queue.interrupt(&ticket).map_err(|_| AgentError::Storage)?;
        }
        Ok(())
    }
}

fn blackchpok_directory(entries: Vec<Entry>) -> Vec<(String, bool)> {
    entries.into_iter().map(|e| (e.name, e.kind == crate::blackchpok_verification::EntryKind::Directory)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, fs, path::PathBuf, sync::atomic::AtomicU64};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p=std::env::temp_dir().join(format!("chpok-agent-{}-{}-{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&p).unwrap(); Self(p)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }

    // Deterministic test adapter, not an inference runtime.
    struct Script { actions: VecDeque<Action>, used: u32, calls: usize, output: u32 }
    impl Script {
        fn new(actions: Vec<Action>) -> Self { Self{actions:actions.into(),used:500,calls:0,output:0} }
    }
    impl LocalModel for Script {
        fn context_window(&self)->u32 { 2048 }
        fn prompt_tokens(&mut self,_:&Prompt<'_>)->Result<u32,ModelError> { Ok(self.used) }
        fn generate(&mut self,_:&Prompt<'_>,max:u32,_:&AtomicBool)->Result<Action,ModelError> {
            self.calls+=1;self.output=max;self.actions.pop_front().ok_or(ModelError::Unavailable)
        }
    }
    fn setup(mode:PermissionMode)->(Temp,Temp,Agent) {
        let p=Temp::new();let w=Temp::new();
        fs::write(w.0.join("a.rs"),b"one\r\ntwo\r\n").unwrap();
        let mut a=Agent::open(&p.0,&w.0,mode).unwrap();
        a.enqueue("job".into(),"chat".into(),"edit second line".into(),true,vec![]).unwrap();
        assert!(a.start_next("chat").unwrap());
        (p,w,a)
    }
    fn read()->Action {Action::Read{path:"a.rs".into()}}
    fn edit()->Action {Action::EditLines{path:"a.rs".into(),start:2,end:2,replacement:"three".into()}}
    #[test]
    fn native_loop_read_review_edit_and_persist_result() {
        let (p,w,mut a)=setup(PermissionMode::Workspace);
        let mut m=Script::new(vec![read(),edit(),Action::Final{text:"verified by host".into()}]);
        let stop=AtomicBool::new(false);
        assert_eq!(a.step(&mut m,4096,&stop),Ok(Step::Observation));
        assert_eq!(m.output,1344);
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::EditReview));
        assert_eq!(a.edit_review().unwrap().proposed(),b"one\r\nthree\r\n");
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::EditReview));
        assert_eq!(m.calls,2);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        a.review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::ResultReview));
        assert_eq!(a.tasks()[0].status,TaskStatus::Active);
        a.review_result(true).unwrap();
        drop(a);
        let a=Agent::open(&p.0,&w.0,PermissionMode::Workspace).unwrap();
        assert_eq!(a.tasks()[0].status,TaskStatus::Done);
        assert_eq!(a.tasks()[0].result,"verified by host");
        assert_eq!(a.tasks()[0].journal_summary().unwrap().confirmed_effect,1);
    }
    #[test]
    fn no_read_no_edit_rejection_and_read_only() {
        let (_p,w,mut a)=setup(PermissionMode::Workspace);
        let mut m=Script::new(vec![edit(),read(),edit()]);
        let stop=AtomicBool::new(false);
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::Observation));
        assert_eq!(a.events().last(),Some(&Event::ToolRejected(ToolCode::StaleRevision)));
        a.step(&mut m,100,&stop).unwrap();
        a.step(&mut m,100,&stop).unwrap();
        assert_eq!(a.review_edit(false,[0;16],[0;16]),Ok(None));
        assert!(a.tasks()[0].receipts().unwrap().is_empty());
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        let (_p,_w,mut a)=setup(PermissionMode::ReadOnly);
        let mut m=Script::new(vec![read(),edit()]);
        a.step(&mut m,100,&stop).unwrap();
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::Observation));
        assert_eq!(a.events().last(),Some(&Event::ToolRejected(ToolCode::PermissionDenied)));
    }
    #[test]
    fn context_budget_and_stop_do_not_generate_or_requeue() {
        let (p,w,mut a)=setup(PermissionMode::Workspace);
        let mut m=Script::new(vec![read()]);
        m.used=2048;
        let stop=AtomicBool::new(false);
        assert_eq!(a.step(&mut m,100,&stop),Err(AgentError::ContextFull));
        assert_eq!(m.calls,0);
        stop.store(true,Ordering::Release);
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::Stopped));
        assert_eq!(a.phase(),Phase::Fenced);
        assert!(a.tasks()[0].recovery_required);
        drop(a);
        let a=Agent::open(&p.0,&w.0,PermissionMode::Workspace).unwrap();
        assert_eq!(a.phase(),Phase::Fenced);
    }
    #[test]
    fn blackchpok_live_correction_admission_preserves_review_and_active_work(){
        let (_p,w,mut a)=setup(PermissionMode::Workspace);
        a.enqueue("later".into(),"chat".into(),"old goal".into(),false,vec!["job".into()]).unwrap();
        let mut m=Script::new(vec![read(),edit(),Action::Final{text:"verified".into()}]);
        let stop=AtomicBool::new(false);
        a.step(&mut m,100,&stop).unwrap();
        a.step(&mut m,100,&stop).unwrap();
        let change=BlackchpokPendingRevision{id:"later".into(),expected_goal:"old goal".into(),revised_goal:"new goal".into()};
        assert_eq!(a.blackchpok_admit_correction("foreign".into(),"other".into(),"wrong scope".into(),&[]),Err(AgentError::InvalidState));
        a.blackchpok_admit_correction("correction".into(),"chat".into(),"user correction".into(),&[change]).unwrap();
        assert_eq!(a.phase(),Phase::AwaitingEditReview);
        assert_eq!(a.edit_review().unwrap().proposed(),b"one\r\nthree\r\n");
        assert_eq!(m.calls,2);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        a.review_edit(true,[1;16],[2;16]).unwrap();
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::ResultReview));
        a.review_result(true).unwrap();
        assert!(a.start_next("chat").unwrap());
        assert_eq!(a.tasks().iter().find(|t|t.status==TaskStatus::Active).unwrap().spec.id,"correction");
        assert_eq!(a.tasks().iter().find(|t|t.spec.id=="later").unwrap().spec.goal,"new goal");
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
    }
    #[test]
    fn blackchpok_active_goal_correction_invalidates_only_uncommitted_proposals(){
        let (p,w,mut a)=setup(PermissionMode::Workspace);
        a.enqueue("later".into(),"chat".into(),"old goal".into(),false,vec!["job".into()]).unwrap();
        let mut m=Script::new(vec![read(),edit(),read(),
            Action::EditLines{path:"a.rs".into(),start:2,end:2,replacement:"four".into()},
            Action::Final{text:"obsolete final".into()}]);
        let stop=AtomicBool::new(false);
        a.step(&mut m,100,&stop).unwrap();a.step(&mut m,100,&stop).unwrap();
        a.review_edit(true,[1;16],[2;16]).unwrap();
        a.step(&mut m,100,&stop).unwrap();a.step(&mut m,100,&stop).unwrap();
        assert_eq!(a.edit_review().unwrap().proposed(),b"one\r\nfour\r\n");
        let journal=a.tasks()[0].receipts().unwrap().to_vec();
        let ticket=a.blackchpok_ticket().unwrap();
        let rev=BlackchpokPendingRevision{id:"later".into(),expected_goal:"old goal".into(),revised_goal:"new goal".into()};
        assert_eq!(a.blackchpok_revise_active_goal("bad".into(),"chat".into(),"change".into(),"stale","new", &[]),Err(AgentError::InvalidState));
        assert!(a.edit_review().is_some());
        a.blackchpok_revise_active_goal("correction".into(),"chat".into(),"verify revised contract".into(),
            "edit second line","keep three and check contract",&[rev]).unwrap();
        assert_eq!(a.blackchpok_ticket().unwrap(),ticket);
        assert_eq!(a.tasks()[0].receipts().unwrap(),journal.as_slice());
        assert_eq!(a.tasks()[0].spec.goal,"keep three and check contract");
        assert_eq!(a.active.as_ref().unwrap().goal,"keep three and check contract");
        assert!(a.active.as_ref().unwrap().last_read.is_none());
        assert_eq!(a.phase(),Phase::Running);
        assert!(a.edit_review().is_none());
        assert_eq!(a.review_edit(true,[3;16],[4;16]),Err(AgentError::InvalidState));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
        assert_eq!(a.step(&mut m,100,&stop),Ok(Step::ResultReview));
        a.blackchpok_revise_active_goal("second".into(),"chat".into(),"verify again".into(),
            "keep three and check contract","newest contract",&[]).unwrap();
        assert!(a.result_review().is_none());
        assert_eq!(a.review_result(true),Err(AgentError::InvalidState));
        assert_eq!(a.phase(),Phase::Running);
        assert_eq!(a.tasks()[0].receipts().unwrap(),journal.as_slice());
        drop(a);
        let a=Agent::open(&p.0,&w.0,PermissionMode::Workspace).unwrap();
        assert_eq!(a.phase(),Phase::Fenced); // Existing restart reconciliation gate.
        assert_eq!(a.tasks()[0].spec.goal,"newest contract");
        assert_eq!(a.tasks()[0].receipts().unwrap(),journal.as_slice());
        assert_eq!(a.tasks().iter().find(|t|t.spec.id=="later").unwrap().spec.goal,"new goal");
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
    }
    #[test]
    fn blackchpok_correction_during_inference_is_queued_then_durable_before_action(){
        struct During {
            tx:BlackchpokCorrectionSender,
            request:BlackchpokCorrectionRequest,
            receipt:Option<mpsc::Receiver<Result<(),AgentError>>>,
            calls:usize,
        }
        impl LocalModel for During {
            fn context_window(&self)->u32{2048}
            fn prompt_tokens(&mut self,_:&Prompt<'_>)->Result<u32,ModelError>{Ok(500)}
            fn generate(&mut self,prompt:&Prompt<'_>,_:u32,stop:&AtomicBool)->Result<Action,ModelError>{
                self.calls+=1;
                if self.calls==1{
                    assert_eq!(prompt.goal,"edit second line");
                    let tx=self.tx.clone();let request=self.request.clone();
                    // Independent producer while the model adapter is busy.
                    let receipt=std::thread::spawn(move||tx.blackchpok_try_submit(&request).unwrap()).join().unwrap();
                    assert_eq!(receipt.try_recv(),Err(mpsc::TryRecvError::Empty));
                    assert!(!stop.load(Ordering::Acquire));
                    self.receipt=Some(receipt);
                    Ok(Action::Final{text:"obsolete goal result".into()})
                }else{
                    assert_eq!(prompt.goal,"revised goal");
                    Ok(read())
                }
            }
        }
        let (p,w,mut a)=setup(PermissionMode::Workspace);
        let (tx,inbox)=blackchpok_correction_channel();
        let ticket=a.blackchpok_active_ticket().unwrap();
        let request=BlackchpokCorrectionRequest{id:"correction".into(),chat:"chat".into(),goal:"new intent".into(),
            revisions:vec![],active:Some(BlackchpokActiveRevision{ticket:ticket.clone(),
                expected:"edit second line".into(),revised:"revised goal".into()})};
        let mut m=During{tx,request,receipt:None,calls:0};
        let stop=AtomicBool::new(false);
        assert_eq!(a.blackchpok_step_with_inbox(&mut m,100,&stop,Some(&inbox)),Ok(Step::Observation));
        assert_eq!(m.receipt.take().unwrap().try_recv(),Ok(Ok(())));
        assert_eq!(a.blackchpok_active_ticket(),Some(ticket));
        assert_eq!(a.tasks()[0].spec.goal,"revised goal");
        assert!(a.result_review().is_none());assert!(!stop.load(Ordering::Acquire));
        assert_eq!(a.blackchpok_step_with_inbox(&mut m,100,&stop,Some(&inbox)),Ok(Step::Observation));
        assert_eq!(m.calls,2);
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        drop(a);
        let a=Agent::open(&p.0,&w.0,PermissionMode::Workspace).unwrap();
        assert_eq!(a.tasks()[0].spec.goal,"revised goal");
        assert!(a.tasks().iter().any(|t|t.spec.id=="correction"));
    }

    #[test]
    fn blackchpok_correction_transport_bounds_stale_ticket_and_stop(){
        let (_p,_w,mut a)=setup(PermissionMode::Workspace);
        let (tx,inbox)=blackchpok_correction_channel();
        let mut ticket=a.blackchpok_active_ticket().unwrap();ticket.attempt+=1;
        let request=BlackchpokCorrectionRequest{id:"stale".into(),chat:"chat".into(),goal:"change".into(),
            revisions:vec![],active:Some(BlackchpokActiveRevision{ticket,expected:"edit second line".into(),revised:"new".into()})};
        let ack=tx.blackchpok_try_submit(&request).unwrap();
        let stop=AtomicBool::new(true);
        assert_eq!(a.blackchpok_drain_corrections(&inbox,&stop),Ok(false));
        assert_eq!(ack.try_recv(),Err(mpsc::TryRecvError::Empty));
        stop.store(false,Ordering::Release);
        assert_eq!(a.blackchpok_drain_corrections(&inbox,&stop),Ok(false));
        assert_eq!(ack.try_recv(),Ok(Err(AgentError::InvalidState)));
        assert_eq!(a.tasks().len(),1);
        let mut oversized=request.clone();oversized.goal="x".repeat(1024*1024+1);
        assert!(matches!(tx.blackchpok_try_submit(&oversized),Err(BlackchpokCorrectionSendError::Invalid)));
        for _ in 0..BLACKCHPOK_CORRECTION_CAPACITY{assert!(tx.blackchpok_try_submit(&request).is_ok());}
        assert!(matches!(tx.blackchpok_try_submit(&request),Err(BlackchpokCorrectionSendError::Full)));
        drop(inbox);
        assert!(matches!(tx.blackchpok_try_submit(&request),Err(BlackchpokCorrectionSendError::Closed)));
    }
    #[test]
    fn blackchpok_driver_advances_verified_tasks_and_retries_unverified_result(){
        let (p,w,mut a)=setup(PermissionMode::Workspace);
        a.enqueue("next".into(),"chat".into(),"check file".into(),false,vec!["job".into()]).unwrap();
        let mut m=Script::new(vec![read(),edit(),Action::Final{text:"unsupported".into()},
            Action::Final{text:"checked".into()},read(),Action::Final{text:"read verified".into()}]);
        let stop=AtomicBool::new(false);
        let mut reviews=0;
        let outcome=a.blackchpok_drive_slice("chat",&mut m,100,16,&stop,None,
            |_,review|{
                assert_eq!(review.proposed(),b"one\r\nthree\r\n");
                BlackchpokEditVerdict::Approve{id:[1;16],binding:[2;16]}
            },|ticket,goal,text|{
                reviews+=1;
                if ticket.id=="job"{
                    assert_eq!(goal,"edit second line");
                    if text=="unsupported"{return BlackchpokResultVerdict::Reject;}
                    assert_eq!(text,"checked");
                }else{
                    assert_eq!(ticket.id,"next");assert_eq!(goal,"check file");
                    assert_eq!(text,"read verified");
                }
                BlackchpokResultVerdict::Verified
            }).unwrap();
        assert_eq!(outcome,BlackchpokDriveOutcome::NoReady);
        assert_eq!(m.calls,6);assert_eq!(reviews,3);
        assert!(a.tasks().iter().all(|t|t.status==TaskStatus::Done));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\nthree\r\n");
        drop(a);
        let a=Agent::open(&p.0,&w.0,PermissionMode::Workspace).unwrap();
        assert!(a.tasks().iter().all(|t|t.status==TaskStatus::Done));
    }

    #[test]
    fn blackchpok_driver_rechecks_correction_after_review_and_honors_defer(){
        let (_p,w,mut a)=setup(PermissionMode::Workspace);
        let (tx,inbox)=blackchpok_correction_channel();
        let request=BlackchpokCorrectionRequest{id:"correction".into(),chat:"chat".into(),goal:"new intent".into(),
            revisions:vec![],active:Some(BlackchpokActiveRevision{
                ticket:a.blackchpok_active_ticket().unwrap(),expected:"edit second line".into(),revised:"revised goal".into()})};
        let mut receipt=None;
        let mut m=Script::new(vec![read(),edit(),Action::Final{text:"not yet verified".into()}]);
        let stop=AtomicBool::new(false);
        let result=a.blackchpok_drive_slice("chat",&mut m,100,8,&stop,Some(&inbox),
            |_,_|{
                receipt=Some(tx.blackchpok_try_submit(&request).unwrap());
                BlackchpokEditVerdict::Approve{id:[1;16],binding:[2;16]}
            },|_,goal,_|{
                assert_eq!(goal,"revised goal");
                BlackchpokResultVerdict::Defer
            }).unwrap();
        assert_eq!(result,BlackchpokDriveOutcome::ReviewDeferred);
        assert_eq!(receipt.unwrap().try_recv(),Ok(Ok(())));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"one\r\ntwo\r\n");
        assert!(a.tasks()[0].receipts().unwrap().is_empty());
        assert_eq!(a.phase(),Phase::AwaitingResultReview);
        assert_eq!(a.tasks()[0].status,TaskStatus::Active);
        stop.store(true,Ordering::Release);
        assert_eq!(a.blackchpok_drive_slice("chat",&mut m,100,8,&stop,Some(&inbox),
            |_,_|panic!("stopped"),|_,_,_|panic!("stopped")),Ok(BlackchpokDriveOutcome::Stopped));
        assert_eq!(m.calls,3);
    }
    #[test]
    fn intervening_revision_never_overwritten() {
        let (_p,w,mut a)=setup(PermissionMode::Workspace);
        let mut m=Script::new(vec![read(),edit()]);
        let stop=AtomicBool::new(false);
        a.step(&mut m,100,&stop).unwrap();a.step(&mut m,100,&stop).unwrap();
        fs::write(w.0.join("a.rs"),b"external change").unwrap();
        assert_eq!(a.review_edit(true,[1;16],[2;16]),Err(AgentError::Tool(ToolCode::StaleRevision)));
        assert_eq!(fs::read(w.0.join("a.rs")).unwrap(),b"external change");
        assert!(a.tasks()[0].receipts().unwrap().is_empty());
    }
}
