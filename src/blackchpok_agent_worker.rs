//! First-party material under BCCL-1.0; see LICENSE. Third-party rights preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-AGENT-WORKER; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: one trusted-host read-only task off the GUI thread.
//! BOUNDARY: no loader or admission authority; factory supplied by trusted host.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use crate::{blackchpok_agent::{BlackChpokAgent,BlackChpokAgentError as E,BlackChpokAgentStep,
    BlackChpokLocalModel,BlackChpokModelError},blackchpok_queue::BlackChpokNativeQueue,
    blackchpok_verification::BlackChpokPermissionMode};
use std::{io,path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},
    mpsc::{self,Receiver,SyncSender}},thread::{self,JoinHandle},time::{Duration,Instant}};

const BLACKCHPOK_REVIEW_TIMEOUT:Duration=Duration::from_secs(600);
const BLACKCHPOK_REVIEW_POLL:Duration=Duration::from_millis(50);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum BlackChpokWorkerStatus{Accepted,Stopped,NoTask}
pub(crate) struct BlackChpokWorkerExit{
    pub(crate) queue:Option<BlackChpokNativeQueue>,
    pub(crate) result:Result<BlackChpokWorkerStatus,E>,
}

/// Common one-task host review boundary. No edit is accepted here, even
/// if a caller supplies an agent with broader permissions. The host may
/// accept only the exact result that it was shown; rejecting stops work.
pub(crate) fn blackchpok_execute_host_review(agent:&mut BlackChpokAgent,model:&mut impl BlackChpokLocalModel,
    requested_tokens:u32,max_steps:u32,stop:&AtomicBool,
    review:impl FnOnce(&BlackChpokAgent,&str)->bool)->Result<BlackChpokWorkerStatus,E>{
    match agent.blackchpok_run_to_review(model,requested_tokens,max_steps,stop)?{
        BlackChpokAgentStep::Stopped=>Ok(BlackChpokWorkerStatus::Stopped),
        BlackChpokAgentStep::ResultReview=>{
            if stop.load(Ordering::Acquire){agent.blackchpok_stop()?;return Ok(BlackChpokWorkerStatus::Stopped);}
            let text=agent.blackchpok_result_review().ok_or(E::InvalidState)?;
            if !review(agent,text)||stop.load(Ordering::Acquire){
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

pub(crate) struct BlackChpokAgentWorker{
    stop:Arc<AtomicBool>,
    reviews:Receiver<String>,
    decision:SyncSender<()>,
    thread:Option<JoinHandle<BlackChpokWorkerExit>>,
    review:Option<String>,
    decided:bool,
}
impl BlackChpokAgentWorker{
    /// The model is created and destroyed on this worker; it need not be
    /// Send. Only the trusted factory and the existing queue lease cross
    /// threads. Matching hashes alone cannot construct an admitted factory.
    pub(crate) fn blackchpok_start<M,F>(queue:BlackChpokNativeQueue,workspace:PathBuf,chat:String,factory:F)
        ->io::Result<Self>
    where M:BlackChpokLocalModel+'static,
          F:FnOnce(&AtomicBool)->Result<M,BlackChpokModelError>+Send+'static{
        let stop=Arc::new(AtomicBool::new(false));
        let flag=stop.clone();
        let (review_tx,reviews)=mpsc::sync_channel(1);
        let (decision,decision_rx)=mpsc::sync_channel(1);
        let thread=thread::Builder::new().name("blackchpok_agent_worker".into()).spawn(move||{
            // No reservation or model load on a pre-cancelled launch.
            if flag.load(Ordering::Acquire){return BlackChpokWorkerExit{queue:Some(queue),result:Ok(BlackChpokWorkerStatus::Stopped)};}
            let mut agent=match BlackChpokAgent::blackchpok_from_queue(queue,&workspace,BlackChpokPermissionMode::ReadOnly){
                Ok(a)=>a,Err(e)=>return BlackChpokWorkerExit{queue:None,result:Err(e)},
            };
            let result=(||{
                if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                if !agent.blackchpok_start_next(&chat)?{return Ok(BlackChpokWorkerStatus::NoTask);}
                if flag.load(Ordering::Acquire){return Ok(BlackChpokWorkerStatus::Stopped);}
                let mut model=match factory(&flag){
                    Ok(m)=>m,
                    Err(BlackChpokModelError::Cancelled)=>return Ok(BlackChpokWorkerStatus::Stopped),
                    Err(e)=>return Err(E::Model(e)),
                };
                blackchpok_execute_host_review(&mut agent,&mut model,128,32,&flag,|_,text|{
                    if review_tx.try_send(text.to_owned()).is_err(){return false;}
                    let deadline=Instant::now()+BLACKCHPOK_REVIEW_TIMEOUT;
                    loop{
                        if flag.load(Ordering::Acquire)||Instant::now()>=deadline{return false;}
                        match decision_rx.recv_timeout(BLACKCHPOK_REVIEW_POLL){
                            Ok(())=>return !flag.load(Ordering::Acquire)&&Instant::now()<deadline,
                            Err(mpsc::RecvTimeoutError::Timeout)=>(),
                            Err(mpsc::RecvTimeoutError::Disconnected)=>return false,
                        }
                    }
                })
            })();
            // Preserve the single lease; a failed durable fence takes
            // precedence over model/approval errors. Never reopen silently.
            match agent.blackchpok_release_queue(){
                Ok(queue)=>BlackChpokWorkerExit{queue:Some(queue),result},
                Err(e)=>BlackChpokWorkerExit{queue:None,result:Err(e)},
            }
        })?;
        Ok(Self{stop,reviews,decision,thread:Some(thread),review:None,decided:false})
    }

    pub(crate) fn blackchpok_poll(&mut self)->Option<BlackChpokWorkerExit>{
        if let Ok(text)=self.reviews.try_recv(){
            if !self.decided&&!self.stop.load(Ordering::Acquire){self.review=Some(text);}
        }
        if self.thread.as_ref().is_some_and(|t|t.is_finished()){
            self.review=None;
            return Some(self.thread.take().unwrap().join().unwrap_or(
                BlackChpokWorkerExit{queue:None,result:Err(E::Storage)}));
        }
        None
    }

    pub(crate) fn blackchpok_review(&self)->Option<&str>{
        if self.stop.load(Ordering::Acquire)||self.decided||self.thread.as_ref().is_none_or(|t|t.is_finished()){None}
        else{self.review.as_deref()}
    }

    /// A premature/duplicate approval cannot enter the command channel.
    pub(crate) fn blackchpok_accept(&mut self)->bool{
        if self.blackchpok_review().is_none(){return false;}
        if self.decision.try_send(()).is_err(){return false;}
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
