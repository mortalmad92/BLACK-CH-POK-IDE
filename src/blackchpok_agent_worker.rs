//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-AGENT-WORKER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: one-shot or continuous trusted-host tasks and explicitly approved Guardian edits off the GUI thread.
//! BOUNDARY: no loader or admission authority; factory supplied by trusted host.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, blackchpok_ide/autonomous.py.
#![forbid(unsafe_code)]
use crate::{blackchpok_agent::{BlackChpokAgent,BlackChpokAgentError as E,BlackChpokAgentStep,
    BlackChpokLocalModel,BlackChpokModelError,BlackChpokModelMetrics,BlackChpokResumeScope},blackchpok_queue::BlackChpokNativeQueue,
    blackchpok_verification::{BlackChpokPermissionMode,BlackChpokWorkspaceTools},
    blackchpok_verification_compiler::{BlackChpokCompilerBackend,BlackChpokCompilerError,blackchpok_valid_compiler_profile}};
use std::{io,path::PathBuf,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},
    mpsc::{self,Receiver,SyncSender}},thread::{self,JoinHandle},time::{Duration,Instant}};

use crate::blackchpok_native_profile::BlackChpokV5SessionIdentity;
use crate::blackchpok_host_memory::{BlackChpokHostMemory,BlackChpokMemoryGovernor,
    BlackChpokMemoryPressure,BlackChpokCpuTimes,BlackChpokCpuPacer};

const BLACKCHPOK_RESOURCE_POLL:Duration=Duration::from_secs(1);
const BLACKCHPOK_CPU_PACE:Duration=Duration::from_millis(250);
const BLACKCHPOK_RESIDENT_PROBE:Duration=Duration::from_secs(5);
const BLACKCHPOK_RESIDENT_HOLD_SAMPLES:u8=3;
const BLACKCHPOK_REVIEW_TIMEOUT:Duration=Duration::from_secs(600);
const BLACKCHPOK_REVIEW_POLL:Duration=Duration::from_millis(50);
const BLACKCHPOK_HOT_GOAL_BYTES:usize=8192;
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(crate) struct BlackChpokWorkerMetrics{
    pub(crate) model_loads:u64,
    pub(crate) model_loading:bool,
    pub(crate) model_resident:bool,
    pub(crate) accepted_tasks:u64,
    pub(crate) review_count:u64,
    pub(crate) retrieved_excerpts:usize,
    pub(crate) research_documents:usize,
    pub(crate) research_offline:bool,
    pub(crate) model:Option<BlackChpokModelMetrics>,
    pub(crate) memory_pressure:BlackChpokMemoryPressure,
    pub(crate) memory:BlackChpokHostMemory,
    pub(crate) cpu_busy_percent:Option<u8>,
    pub(crate) cpu_paced:bool,
}
// Reserve a useful structured answer budget from the actual admitted
// model window; the exact tokenizer guard still controls generation.
fn blackchpok_worker_reply_budget(window:u32)->u32{
    (window/8).clamp(128,1024)
}
// Historical counters and hysteresis, sampled only when a new
// task is pending. At least 250ms between CPU counter deltas.
#[derive(Default)]
struct BlackChpokDispatchPacer{
    memory:BlackChpokMemoryGovernor,
    cpu:BlackChpokCpuPacer,
    previous:Option<(Instant,BlackChpokCpuTimes)>,
    busy:Option<u8>,
    paced:bool,
}
impl BlackChpokDispatchPacer{
    fn blackchpok_observe(&mut self,now:Instant,memory:BlackChpokHostMemory,cpu:Option<BlackChpokCpuTimes>)
        ->(BlackChpokMemoryPressure,Option<u8>,bool){
        match (self.previous,cpu){
            (Some((before,prior)),Some(current)) if now.saturating_duration_since(before)>=BLACKCHPOK_CPU_PACE=>{
                self.busy=current.blackchpok_busy_percent(prior);
                self.paced=self.cpu.blackchpok_observe(self.busy);
                self.previous=Some((now,current));
            }
            (None,Some(current))=>{
                self.previous=Some((now,current));self.busy=None;
                self.paced=self.cpu.blackchpok_observe(None);
            }
            (_,None)=>{
                self.previous=None;self.busy=None;
                self.paced=self.cpu.blackchpok_observe(None);
            }
            _=>(),
        }
        (self.memory.blackchpok_observe(memory),self.busy,self.paced)
    }
}
// At safe task boundaries only, extend the historical RAM hysteresis
// with a bounded resident-session release policy. Unknown measurements
// cannot clear a hold, but cannot manufacture evidence for a release.
#[derive(Default)]
struct BlackChpokResidentPressure{
    last:Option<Instant>,held_samples:u8,
}
impl BlackChpokResidentPressure{
    fn blackchpok_due(&self,now:Instant)->bool{
        self.last.is_none_or(|last|now.saturating_duration_since(last)>=BLACKCHPOK_RESIDENT_PROBE)
    }
    fn blackchpok_observe(&mut self,now:Instant,memory:BlackChpokHostMemory,pressure:BlackChpokMemoryPressure)->bool{
        if !self.blackchpok_due(now){return false;}
        self.last=Some(now);
        let valid=matches!((memory.total_bytes,memory.available_bytes),(Some(total),Some(available)) if total>0&&available<=total);
        if valid&&pressure==BlackChpokMemoryPressure::Hold{
            self.held_samples=self.held_samples.saturating_add(1);
        }else{self.held_samples=0;}
        self.held_samples>=BLACKCHPOK_RESIDENT_HOLD_SAMPLES
    }
    fn blackchpok_reset(&mut self){*self=Self::default();}
}
fn blackchpok_idle_backoff(current:Duration)->Duration{
    current.saturating_mul(2).min(Duration::from_millis(500))
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokWorkerStatus{Accepted,Stopped,NoTask,ResourceReleased}
pub(crate) struct BlackChpokWorkerExit{
    pub(crate) queue:Option<BlackChpokNativeQueue>,
    pub(crate) result:Result<BlackChpokWorkerStatus,E>,
    pub(crate) resume:Option<BlackChpokResumeScope>,
}

/// Common one-task host review boundary. No edit is accepted here, even
/// if a caller supplies an agent with broader permissions. The host may
/// accept only the exact result that it was shown; rejecting stops work.
pub(crate) fn blackchpok_execute_host_review(agent:&mut BlackChpokAgent,model:&mut impl BlackChpokLocalModel,
    requested_tokens:u32,max_steps:u32,stop:&AtomicBool,
    review:impl FnOnce(&BlackChpokAgent,&str)->bool)->Result<BlackChpokWorkerStatus,E>{
    blackchpok_execute_review_inner(agent,model,requested_tokens,max_steps,stop,|_|{},|agent,text|Ok(review(agent,text)))
}
fn blackchpok_execute_review_inner(agent:&mut BlackChpokAgent,model:&mut impl BlackChpokLocalModel,
    requested_tokens:u32,max_steps:u32,stop:&AtomicBool,
    measured:impl FnOnce(Option<BlackChpokModelMetrics>),
    review:impl FnOnce(&mut BlackChpokAgent,&str)->Result<bool,E>)->Result<BlackChpokWorkerStatus,E>{
    let boundary=agent.blackchpok_run_to_review(model,requested_tokens,max_steps,stop);
    measured(model.blackchpok_metrics());
    match boundary?{
        BlackChpokAgentStep::Stopped=>Ok(BlackChpokWorkerStatus::Stopped),
        BlackChpokAgentStep::ResultReview=>{
            if stop.load(Ordering::Acquire){agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);}
            let text=agent.blackchpok_result_review().ok_or(E::InvalidState)?.to_owned();
            if !review(agent,&text)?||stop.load(Ordering::Acquire){
                agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);
            }
            match agent.blackchpok_review_result_cancellable(true,stop){
                Ok(())=>Ok(BlackChpokWorkerStatus::Accepted),
                Err(E::Cancelled)=>Ok(BlackChpokWorkerStatus::Stopped),
                Err(e)=>Err(e),
            }
        }
        _=>{agent.blackchpok_stop()?;Err(E::InvalidState)}
    }
}

// Only a trusted host can supply this backend and exact admitted profile.
// No discovery or admission by the model or UI.
pub(crate) struct BlackChpokWorkerCompiler{
    profile:String,
    backend:Box<dyn BlackChpokCompilerBackend+Send>,
}
impl BlackChpokWorkerCompiler{
    pub(crate) fn blackchpok_check_admitted_workspace(&self,workspace:&std::path::Path)->io::Result<&str>{
        if self.backend.blackchpok_profile()!=self.profile||self.backend.blackchpok_check_workspace(workspace).is_err(){
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(&self.profile)
    }
    pub(crate) fn blackchpok_new(profile:String,backend:impl BlackChpokCompilerBackend+Send+'static)->io::Result<Self>{
        if !blackchpok_valid_compiler_profile(&profile)||backend.blackchpok_profile()!=profile{
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self{profile,backend:Box::new(backend)})
    }
}
impl BlackChpokCompilerBackend for BlackChpokWorkerCompiler{
    fn blackchpok_profile(&self)->&str{self.backend.blackchpok_profile()}
    fn blackchpok_check_workspace(&self,workspace:&std::path::Path)->Result<(),BlackChpokCompilerError>{
        self.backend.blackchpok_check_workspace(workspace)
    }
    fn blackchpok_check_metadata(&mut self,source:&str,stop:&AtomicBool)->Result<Vec<u8>,BlackChpokCompilerError>{
        self.backend.blackchpok_check_metadata(source,stop)
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokWorkerReviewKind{Result,Edit}
struct BlackChpokWorkerReview{sequence:u64,kind:BlackChpokWorkerReviewKind,text:String}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BlackChpokWorkerDecision{Accept,Reject}
struct BlackChpokSequencedDecision{sequence:u64,decision:BlackChpokWorkerDecision}

// One bounded task across review boundaries; compiler errors use the
// already implemented typed repair loop. Never write before exact approval.
fn blackchpok_execute_guardian_review(agent:&mut BlackChpokAgent,model:&mut impl BlackChpokLocalModel,
    compiler:&mut BlackChpokWorkerCompiler,requested:u32,stop:&AtomicBool,
    mut measured:impl FnMut(Option<BlackChpokModelMetrics>),
    mut review:impl FnMut(&mut BlackChpokAgent,BlackChpokWorkerReviewKind,&str)->Result<Option<BlackChpokWorkerDecision>,E>)
    ->Result<BlackChpokWorkerStatus,E>{
    let mut edits=0;
    loop{
        let boundary=agent.blackchpok_run_guardian_to_review(model,compiler,requested,32,stop);
        measured(model.blackchpok_metrics());
        match boundary?{
            BlackChpokAgentStep::Stopped=>return Ok(BlackChpokWorkerStatus::Stopped),
            BlackChpokAgentStep::EditReview=>{
                if edits>=8{agent.blackchpok_stop()?;return Err(E::ContextFull);}
                if stop.load(Ordering::Acquire){agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);}
                let edit=agent.blackchpok_edit_review().ok_or(E::InvalidState)?;
                let before=std::str::from_utf8(edit.blackchpok_before()).map_err(|_|E::InvalidState)?;
                let after=std::str::from_utf8(edit.blackchpok_proposed()).map_err(|_|E::InvalidState)?;
                // Exact, escaped text: invisible/control characters cannot
                // conceal a change. Never present a truncated approval.
                let text=format!("Path: {:?}\nCompiler receipt: {}\nBefore: {before:?}\nAfter: {after:?}",
                    edit.blackchpok_path(),if edit.blackchpok_compiler_verified(){"verified"}else{"not applicable"});
                let decision=review(agent,BlackChpokWorkerReviewKind::Edit,&text)?;
                if stop.load(Ordering::Acquire)||decision.is_none(){
                    agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);
                }
                edits+=1;
                match decision{
                    Some(BlackChpokWorkerDecision::Accept)=>{
                        agent.blackchpok_check_compiler_authority(compiler)?;
                        match agent.blackchpok_approve_worker_edit(stop){
                            Ok(())=>(),
                            Err(E::Cancelled)=>return Ok(BlackChpokWorkerStatus::Stopped),
                            Err(e)=>return Err(e),
                        }
                    },
                    // Rejection returns exact typed feedback to the model.
                    // IDs are ignored on the non-effect branch. A fresh
                    // guarded read is required before another proposal.
                    Some(BlackChpokWorkerDecision::Reject)=>{agent.blackchpok_review_edit(false,[0;16],[0;16])?;}
                    None=>unreachable!(),
                }
            }
            BlackChpokAgentStep::ResultReview=>{
                if stop.load(Ordering::Acquire){agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);}
                let text=agent.blackchpok_result_review().ok_or(E::InvalidState)?.to_owned();
                if review(agent,BlackChpokWorkerReviewKind::Result,&text)?!=Some(BlackChpokWorkerDecision::Accept)||stop.load(Ordering::Acquire){
                    agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);
                }
                // Even a text-only final result can settle a plan and
                // create durable child tasks. The independently admitted
                // compiler must still authorize this workspace/session.
                agent.blackchpok_check_compiler_authority(compiler)?;
                return match agent.blackchpok_review_result_cancellable(true,stop){
                    Ok(())=>Ok(BlackChpokWorkerStatus::Accepted),
                    Err(E::Cancelled)=>Ok(BlackChpokWorkerStatus::Stopped),
                    Err(e)=>Err(e),
                };
            }
            _=>{agent.blackchpok_stop()?;return Err(E::InvalidState);}
        }
    }
}

pub(crate) struct BlackChpokAgentWorker{
    stop:Arc<AtomicBool>,
    reviews:Receiver<BlackChpokWorkerReview>,
    decision:SyncSender<BlackChpokSequencedDecision>,
    thread:Option<JoinHandle<BlackChpokWorkerExit>>,
    review:Option<BlackChpokWorkerReview>,
    decided:bool,
    continuous:bool,
    idle:Arc<AtomicBool>,
    goals:SyncSender<String>,
    goal_acks:Receiver<Result<(),E>>,
    goal_pending:bool,
    goal_ack:Option<Result<(),E>>,
    metrics:Arc<Mutex<BlackChpokWorkerMetrics>>,
}
impl BlackChpokAgentWorker{
    /// The model is created and destroyed on this worker; it need not be
    /// Send. Only the trusted factory and the existing queue lease cross
    /// threads. Matching hashes alone cannot construct an admitted factory.
    pub(crate) fn blackchpok_start<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F)
        ->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned(&mut Some(queue),workspace,chat,factory,false,None,None,None,None)
    }
    pub(crate) fn blackchpok_start_continuous<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F)
        ->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned(&mut Some(queue),workspace,chat,factory,true,None,None,None,None)
    }
    pub(crate) fn blackchpok_start_guardian<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F,
        compiler:BlackChpokWorkerCompiler)->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned(&mut Some(queue),workspace,chat,factory,true,Some(compiler),None,None,None)
    }
    pub(crate) fn blackchpok_start_guardian_research<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F,
        compiler:BlackChpokWorkerCompiler,research:crate::blackchpok_public_research::BlackChpokPublicResearch)->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned(&mut Some(queue),workspace,chat,factory,true,Some(compiler),Some(research),None,None)
    }
    pub(crate) fn blackchpok_start_resumed<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F,
        compiler:Option<BlackChpokWorkerCompiler>,research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,
        resume:BlackChpokResumeScope)->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned(&mut Some(queue),workspace,chat,factory,true,compiler,research,Some(resume),None)
    }
    pub(crate) fn blackchpok_start_owned<M,F>(queue:&mut Option<BlackChpokNativeQueue>,workspace:PathBuf,chat:String,factory:F,continuous:bool,
        compiler:Option<BlackChpokWorkerCompiler>,research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,
        resume:Option<BlackChpokResumeScope>,model_identity:Option<BlackChpokV5SessionIdentity>)
        ->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        Self::blackchpok_start_owned_scoped(queue,workspace,chat,factory,continuous,compiler,research,resume,model_identity,None)
    }

    pub(crate) fn blackchpok_start_owned_scoped<M,F>(queue:&mut Option<BlackChpokNativeQueue>,workspace:PathBuf,chat:String,factory:F,continuous:bool,
        mut compiler:Option<BlackChpokWorkerCompiler>,mut research:Option<crate::blackchpok_public_research::BlackChpokPublicResearch>,
        resume:Option<BlackChpokResumeScope>,model_identity:Option<BlackChpokV5SessionIdentity>,tools:Option<BlackChpokWorkspaceTools>)
        ->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        if queue.is_none(){return Err(io::ErrorKind::NotFound.into());}
        let (queue_tx,queue_rx)=mpsc::sync_channel::<BlackChpokNativeQueue>(1);
        let stop=Arc::new(AtomicBool::new(false));
        let flag=stop.clone();
        let idle=Arc::new(AtomicBool::new(false));let waiting=idle.clone();
        let metrics=Arc::new(Mutex::new(BlackChpokWorkerMetrics::default()));
        let measured=metrics.clone();
        let (goals,goal_rx)=mpsc::sync_channel::<String>(1);
        let (goal_ack_tx,goal_acks)=mpsc::sync_channel(1);
        let (review_tx,reviews)=mpsc::sync_channel(1);
        let (decision,decision_rx)=mpsc::sync_channel::<BlackChpokSequencedDecision>(1);
        let thread=thread::Builder::new().name("blackchpok_agent_worker".into()).spawn(move||{
            // Acquire the single writer only after successful OS thread
            // creation. On spawn failure the host retains its queue.
            let queue=match queue_rx.recv(){
                Ok(queue)=>queue,Err(_)=>return BlackChpokWorkerExit{queue:None,result:Err(E::Storage),resume},
            };
            // No reservation or model load on a pre-cancelled launch.
            if flag.load(Ordering::Acquire){return BlackChpokWorkerExit{queue:Some(queue),result:Ok(BlackChpokWorkerStatus::Stopped),resume};}
            if resume.as_ref().is_some_and(|scope|!scope.blackchpok_check_compiler_profile(
                compiler.as_ref().map(|backend|backend.profile.as_str()))||scope.blackchpok_model_identity()!=model_identity)
                ||compiler.as_ref().is_some_and(|backend|backend.blackchpok_check_workspace(&workspace).is_err()
                    ||backend.blackchpok_profile()!=backend.profile){
                // Reject before reservation or model load; return the exact
                // writer and previous continuation unchanged.
                return BlackChpokWorkerExit{queue:Some(queue),result:Err(E::InvalidState),resume};
            }
            let mode=if compiler.is_some(){BlackChpokPermissionMode::Workspace}else{BlackChpokPermissionMode::ReadOnly};
            let mut agent=match BlackChpokAgent::blackchpok_from_queue_prepared(queue,&workspace,mode,Some(&chat),resume.as_ref(),tools){
                Ok(a)=>a,Err((queue,e))=>return BlackChpokWorkerExit{queue:Some(queue),result:Err(e),resume},
            };
            // A factory failure before reservation is not an uncertain
            // task effect. Preserve the continuation, not the factory.
            let mut load_failed=false;
            let result=(||{
                if let Some(compiler)=compiler.as_ref(){
                    if compiler.blackchpok_profile()!=compiler.profile{return Err(E::InvalidState);}
                    agent.blackchpok_require_compiler(&compiler.profile)?;
                }
                if continuous{agent.blackchpok_enable_history()?;}
                let mut sequence=0u64;
                let mut factory=Some(factory);
                let mut model=None;
                let mut pacing=BlackChpokDispatchPacer::default();
                let mut resident_pressure=BlackChpokResidentPressure::default();
                // Only this worker writes the queue. The UI receives a
                // success acknowledgment *after* the durable commit.
                let persist=|agent:&mut BlackChpokAgent,goal:String|->Result<(),E>{
                    if flag.load(Ordering::Acquire){return Err(E::Cancelled);}
                    let result=agent.blackchpok_enqueue_hot_goal(&chat,goal);
                    if goal_ack_tx.try_send(result).is_err(){return Err(E::Storage);}
                    result
                };
                // Receive hot goals during a protective wait, but do not
                // reserve another task, open a model or publish an effect.
                let wait=|agent:&mut BlackChpokAgent,delay:Duration|->Result<bool,E>{
                    let deadline=Instant::now()+delay;
                    loop{
                        if flag.load(Ordering::Acquire){return Ok(false);}
                        let Some(remaining)=deadline.checked_duration_since(Instant::now())else{return Ok(true);};
                        match goal_rx.recv_timeout(remaining.min(BLACKCHPOK_REVIEW_POLL)){
                            Ok(goal)=>persist(agent,goal)?,
                            Err(mpsc::RecvTimeoutError::Timeout)=>(),
                            Err(mpsc::RecvTimeoutError::Disconnected)=>return Ok(false),
                        }
                    }
                };
                loop{
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    if continuous{
                        if let Ok(goal)=goal_rx.try_recv(){persist(&mut agent,goal)?;}
                    }
                    // Check only at a new task boundary, before the
                    // durable reservation. No interruption or replay
                    // of an in-flight effect. A retained model may be
                    // released only between tasks, never during an effect.
                    // Pending does not imply runnable: a failed dependency
                    // must not keep an otherwise idle session in resource wait.
                    // The same scheduler selects again for durable reservation.
                    let ready=agent.blackchpok_dispatch_ready(&chat)?;
                    if continuous&&ready{
                        loop{
                            let now=Instant::now();let memory=BlackChpokHostMemory::blackchpok_detect();
                            let (pressure,busy,paced)=pacing.blackchpok_observe(now,memory,BlackChpokCpuTimes::blackchpok_detect());
                            if let Ok(mut stats)=measured.lock(){
                                stats.memory_pressure=pressure;stats.memory=memory;stats.cpu_busy_percent=busy;stats.cpu_paced=paced;
                            }
                            if model.is_some()&&resident_pressure.blackchpok_observe(now,memory,pressure){
                                // No active ticket here. Drop model on its
                                // owning thread; no automatic reload from a
                                // consumed one-shot independent admission.
                                return Ok(BlackChpokWorkerStatus::ResourceReleased);
                            }
                            if pressure!=BlackChpokMemoryPressure::Hold{
                                if paced&&!wait(&mut agent,BLACKCHPOK_CPU_PACE)?{
                                    return Ok(BlackChpokWorkerStatus::Stopped);
                                }
                                break;
                            }
                            if !wait(&mut agent,BLACKCHPOK_RESOURCE_POLL)?{
                                return Ok(BlackChpokWorkerStatus::Stopped);
                            }
                        }
                    }
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    if compiler.as_ref().is_some_and(|backend|backend.blackchpok_check_workspace(&workspace).is_err()){
                        return Err(E::InvalidState);
                    }
                    if !ready{
                        if !continuous{return Ok(BlackChpokWorkerStatus::NoTask);}
                        waiting.store(true,Ordering::Release);
                        // No repeated disk writes, workspace scans or model
                        // calls while idle. Only a low-rate RAM probe while
                        // weights are resident, or an explicit hot goal.
                        let mut delay=BLACKCHPOK_REVIEW_POLL;
                        loop{
                            if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                            let now=Instant::now();
                            if model.is_some()&&resident_pressure.blackchpok_due(now){
                                let memory=BlackChpokHostMemory::blackchpok_detect();
                                let pressure=pacing.memory.blackchpok_observe(memory);
                                if let Ok(mut stats)=measured.lock(){stats.memory_pressure=pressure;stats.memory=memory;}
                                if resident_pressure.blackchpok_observe(now,memory,pressure){
                                    return Ok(BlackChpokWorkerStatus::ResourceReleased);
                                }
                            }
                            match goal_rx.recv_timeout(delay){
                                Ok(goal)=>{waiting.store(false,Ordering::Release);persist(&mut agent,goal)?;break;}
                                Err(mpsc::RecvTimeoutError::Timeout)=>delay=blackchpok_idle_backoff(delay),
                                Err(mpsc::RecvTimeoutError::Disconnected)=>return Ok(BlackChpokWorkerStatus::Stopped),
                            }
                        }
                        continue;
                    }
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    if model.is_none(){
                        if let Ok(mut stats)=measured.lock(){stats.model_loading=true;}
                        let loaded=factory.take().ok_or(E::InvalidState)?(&flag);
                        if let Ok(mut stats)=measured.lock(){stats.model_loading=false;}
                        match loaded{
                            Ok(m)=>{
                                if let Ok(mut stats)=measured.lock(){
                                    stats.model_loads=stats.model_loads.saturating_add(1);stats.model_resident=true;
                                    stats.memory=BlackChpokHostMemory::blackchpok_detect();
                                }
                                model=Some(m);
                                resident_pressure.blackchpok_reset();
                            },
                            Err(BlackChpokModelError::Cancelled)=>return Ok(BlackChpokWorkerStatus::Stopped),
                            Err(e)=>{load_failed=true;return Err(E::Model(e));},
                        }
                    }
                    // Model opening can be slow, cancelled or rejected.
                    // No task has been reserved yet. Recheck the live scope
                    // and compiler, then reserve using the durable scheduler.
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    if compiler.as_ref().is_some_and(|backend|backend.blackchpok_check_workspace(&workspace).is_err()
                        ||backend.blackchpok_profile()!=backend.profile){return Err(E::InvalidState);}
                    // Model preparation and resource waits can outlast a
                    // new user goal. Publish any already-delivered goal
                    // before the scheduler chooses its next durable ticket.
                    // Do not interrupt an existing ticket or replay effects.
                    if continuous{
                        if let Ok(goal)=goal_rx.try_recv(){persist(&mut agent,goal)?;}
                    }
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    if !agent.blackchpok_start_next(&chat)?{
                        if continuous{continue;}else{return Ok(BlackChpokWorkerStatus::NoTask);}
                    }
                    if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                    // An in-flight task is never interrupted by the idle
                    // release policy. Require fresh samples at next boundary.
                    resident_pressure.blackchpok_reset();
                    let model=model.as_mut().ok_or(E::InvalidState)?;
                    if let Some(research)=research.as_mut(){
                        let count=agent.blackchpok_collect_public_research(research,&flag)?;
                        if let Ok(mut stats)=measured.lock(){
                            stats.research_documents=count;
                            stats.research_offline=research.blackchpok_transport_unavailable();
                        }
                    }
                    let retrieved=agent.blackchpok_collect_local_context(model,&flag)?;
                    if let Ok(mut stats)=measured.lock(){stats.retrieved_excerpts=retrieved;}
                    let requested=blackchpok_worker_reply_budget(model.blackchpok_context_window());
                    let mut ask=|agent:&mut BlackChpokAgent,kind:BlackChpokWorkerReviewKind,text:&str|->Result<Option<BlackChpokWorkerDecision>,E>{
                        sequence=sequence.checked_add(1).ok_or(E::Storage)?;
                        let expected=sequence;
                        if review_tx.try_send(BlackChpokWorkerReview{sequence:expected,kind,text:text.to_owned()}).is_err(){return Ok(None);}
                        if let Ok(mut stats)=measured.lock(){stats.review_count=stats.review_count.saturating_add(1);}
                        let deadline=Instant::now()+BLACKCHPOK_REVIEW_TIMEOUT;
                        loop{
                            if flag.load(Ordering::Acquire)||Instant::now()>=deadline{return Ok(None);}
                            if continuous{
                                if let Ok(goal)=goal_rx.try_recv(){persist(agent,goal)?;}
                            }
                            match decision_rx.recv_timeout(BLACKCHPOK_REVIEW_POLL){
                                Ok(message) if message.sequence==expected=>return Ok(
                                    (!flag.load(Ordering::Acquire)&&Instant::now()<deadline).then_some(message.decision)),
                                Ok(_)=>return Ok(None),
                                Err(mpsc::RecvTimeoutError::Timeout)=>(),
                                Err(mpsc::RecvTimeoutError::Disconnected)=>return Ok(None),
                            }
                        }
                    };
                    let metric=|metrics|{if let Ok(mut stats)=measured.lock(){stats.model=metrics;}};
                    let status=if let Some(compiler)=compiler.as_mut(){
                        blackchpok_execute_guardian_review(&mut agent,model,compiler,requested,&flag,metric,&mut ask)
                    }else{
                        blackchpok_execute_review_inner(&mut agent,model,requested,32,&flag,metric,
                            |agent,text|ask(agent,BlackChpokWorkerReviewKind::Result,text).map(|d|d==Some(BlackChpokWorkerDecision::Accept)))
                    };
                    if let Ok(mut stats)=measured.lock(){
                        stats.model=model.blackchpok_metrics();
                        if matches!(status,Ok(BlackChpokWorkerStatus::Accepted)){
                            stats.accepted_tasks=stats.accepted_tasks.saturating_add(1);
                        }
                    }
                    let status=status?;
                    if !continuous||status!=BlackChpokWorkerStatus::Accepted{return Ok(status);}
                    // The same model and queue lease survive task settlement.
                    // Re-enter dispatch: ready user goals outrank agent goals.
                }
            })();
            // The closure owns and drops the model before handing back the
            // queue lease, including the resource-release exit.
            if let Ok(mut stats)=measured.lock(){stats.model_loading=false;stats.model_resident=false;}
            // Preserve the single lease; a failed durable fence takes
            // precedence over model/approval errors. Never reopen silently.
            let (result,resume)=if result==Ok(BlackChpokWorkerStatus::ResourceReleased){
                match agent.blackchpok_resume_scope(&chat){
                    Ok(scope)=>(result,Some(scope.blackchpok_with_model_identity(model_identity))),Err(e)=>(Err(e),None),
                }
            }else if continuous&&(result==Ok(BlackChpokWorkerStatus::Stopped)||load_failed){
                // A clean Stop or rejected model load before reservation
                // is resumable with fresh admission. Active cancellation
                // still goes through the existing fence.
                (result,agent.blackchpok_resume_scope(&chat).ok().map(|scope|scope.blackchpok_with_model_identity(model_identity)))
            }else{(result,None)};
            match agent.blackchpok_release_queue(){
                Ok(queue)=>BlackChpokWorkerExit{queue:Some(queue),result,resume},
                Err(e)=>BlackChpokWorkerExit{queue:None,result:Err(e),resume:None},
            }
        })?;
        let owned=queue.take().expect("checked queue slot");
        if let Err(error)=queue_tx.send(owned){
            *queue=Some(error.0);
            // Receiver is already gone. No live queue or native work.
            drop(thread);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(Self{stop,reviews,decision,thread:Some(thread),review:None,decided:false,
            continuous,idle,goals,goal_acks,goal_pending:false,goal_ack:None,metrics})
    }

    pub(crate) fn blackchpok_poll(&mut self)->Option<BlackChpokWorkerExit>{
        self.blackchpok_poll_goal_ack();
        if let Ok(text)=self.reviews.try_recv(){
            if !self.stop.load(Ordering::Acquire){
                self.decided=false;self.review=Some(text);
            }
        }
        if self.thread.as_ref().is_some_and(|t|t.is_finished()){
            self.review=None;
            let exit=self.thread.take().unwrap().join().unwrap_or(
                BlackChpokWorkerExit{queue:None,result:Err(E::Storage),resume:None});
            self.blackchpok_poll_goal_ack();
            if self.goal_pending{self.goal_pending=false;self.goal_ack=Some(Err(E::Cancelled));}
            return Some(exit);
        }
        None
    }

    fn blackchpok_poll_goal_ack(&mut self){
        if let Ok(ack)=self.goal_acks.try_recv(){self.goal_pending=false;self.goal_ack=Some(ack);}
    }
    pub(crate) fn blackchpok_take_goal_ack(&mut self)->Option<Result<(),E>>{self.goal_ack.take()}
    pub(crate) fn blackchpok_submit_goal(&mut self,goal:&str)->bool{
        let goal=goal.trim();
        if !self.continuous||self.goal_pending||self.goal_ack.is_some()||self.stop.load(Ordering::Acquire)
            ||self.thread.as_ref().is_none_or(|t|t.is_finished())||goal.is_empty()||goal.len()>BLACKCHPOK_HOT_GOAL_BYTES{
            return false;
        }
        if self.goals.try_send(goal.to_owned()).is_err(){return false;}
        self.goal_pending=true;true
    }
    pub(crate) fn blackchpok_metrics(&self)->Option<BlackChpokWorkerMetrics>{
        self.metrics.try_lock().ok().map(|stats|*stats)
    }
    pub(crate) fn blackchpok_goal_pending(&self)->bool{self.goal_pending}
    pub(crate) fn blackchpok_continuous(&self)->bool{self.continuous}
    pub(crate) fn blackchpok_idle(&self)->bool{self.idle.load(Ordering::Acquire)}

    pub(crate) fn blackchpok_review(&self)->Option<&str>{
        if self.stop.load(Ordering::Acquire)||self.decided||self.thread.as_ref().is_none_or(|t|t.is_finished()){None}
        else{self.review.as_ref().map(|r|r.text.as_str())}
    }

    pub(crate) fn blackchpok_review_is_edit(&self)->bool{
        self.blackchpok_review().is_some()&&self.review.as_ref().is_some_and(|r|r.kind==BlackChpokWorkerReviewKind::Edit)
    }

    /// A premature/duplicate approval cannot enter the command channel.
    pub(crate) fn blackchpok_accept(&mut self)->bool{
        self.blackchpok_decide(BlackChpokWorkerDecision::Accept)
    }
    pub(crate) fn blackchpok_reject_edit(&mut self)->bool{
        if !self.blackchpok_review_is_edit(){return false;}
        self.blackchpok_decide(BlackChpokWorkerDecision::Reject)
    }
    fn blackchpok_decide(&mut self,decision:BlackChpokWorkerDecision)->bool{
        if self.blackchpok_review().is_none(){return false;}
        let sequence=self.review.as_ref().unwrap().sequence;
        if self.decision.try_send(BlackChpokSequencedDecision{sequence,decision}).is_err(){return false;}
        self.decided=true;self.review=None;true
    }

    pub(crate) fn blackchpok_stop(&mut self){
        self.stop.store(true,Ordering::Release);self.review=None;
    }
    pub(crate) fn blackchpok_stopping(&self)->bool{self.stop.load(Ordering::Acquire)}
}
impl Drop for BlackChpokAgentWorker{
    fn drop(&mut self){
        // Never join a potentially blocking native call on the GUI thread.
        // Dropped review channels also wake the worker. Abrupt process
        // death is handled by the existing durable queue recovery fence.
        self.blackchpok_stop();
    }
}

#[cfg(test)]
mod blackchpok_worker_budget_tests{
    use super::*;
    #[test]
    fn blackchpok_dispatch_pacing_keeps_memory_hold_on_unknown(){
        let now=Instant::now();
        let gib=1024*1024*1024;
        let m=|available|BlackChpokHostMemory{total_bytes:Some(64*gib),available_bytes:Some(available*gib)};
        let mut p=BlackChpokDispatchPacer::default();
        assert_eq!(p.blackchpok_observe(now,m(3),None).0,BlackChpokMemoryPressure::Hold);
        assert_eq!(p.blackchpok_observe(now+Duration::from_secs(1),BlackChpokHostMemory::default(),None).0,BlackChpokMemoryPressure::Hold);
        assert_eq!(p.blackchpok_observe(now+Duration::from_secs(2),m(5),None).0,BlackChpokMemoryPressure::Hold);
        assert_eq!(p.blackchpok_observe(now+Duration::from_secs(3),m(6),None).0,BlackChpokMemoryPressure::Normal);
    }
    #[test]
    fn blackchpok_resident_release_requires_three_spaced_valid_hold_samples(){
        let start=Instant::now();let gib=1024*1024*1024;
        let m=BlackChpokHostMemory{total_bytes:Some(64*gib),available_bytes:Some(3*gib)};
        let mut policy=BlackChpokResidentPressure::default();
        let hold=BlackChpokMemoryPressure::Hold;
        assert!(!policy.blackchpok_observe(start,m,hold));
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(1),m,hold));
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(5),m,hold));
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(10),BlackChpokHostMemory::default(),hold));
        for seconds in [15,20]{assert!(!policy.blackchpok_observe(start+Duration::from_secs(seconds),m,hold));}
        assert!(policy.blackchpok_observe(start+Duration::from_secs(25),m,hold));
        policy.blackchpok_reset();
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(30),m,hold));
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(35),m,BlackChpokMemoryPressure::Normal));
        assert!(!policy.blackchpok_observe(start+Duration::from_secs(40),m,hold));
    }
    #[test]
    fn blackchpok_reply_budget_is_bounded(){
        assert_eq!(blackchpok_worker_reply_budget(0),128);
        assert_eq!(blackchpok_worker_reply_budget(2048),256);
        assert_eq!(blackchpok_worker_reply_budget(4096),512);
        assert_eq!(blackchpok_worker_reply_budget(u32::MAX),1024);
    }
}
