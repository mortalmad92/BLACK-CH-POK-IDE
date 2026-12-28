//! First-party material under BCCL-1.0; see LICENSE.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-ROLE-PROCESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: reusable owned native development-role lifecycle and bounded IPC.
//! INVARIANT: one in-flight command, exact local receipt, no retry after uncertain effect.
//! BOUNDARY: trusted supervisor and installed executable; no remote command,
//! binary attestation, transport trust provisioning, service registration or live activation.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]

use std::{ffi::{OsStr,OsString},io::{self,Read},path::Path,process::{Child,Command,Stdio},
    sync::mpsc::{self,Receiver,SyncSender},thread::{self,JoinHandle},time::{Duration,Instant}};
use crate::blackchpok_storage_lease::blackchpok_phase_block_store::BlackChpokPhaseBlockIdentity;

#[path="blackchpok_role_protocol.rs"]
mod blackchpok_role_protocol;
use blackchpok_role_protocol::*;

const BLACKCHPOK_ROLE_RESPONSE_TIMEOUT:Duration=Duration::from_secs(30);
const BLACKCHPOK_ROLE_EXIT_TIMEOUT:Duration=Duration::from_secs(5);
const BLACKCHPOK_ROLE_DIAGNOSTIC_MAX:u64=128;

/// Owned direct child only. The caller supplies independently verified
/// receipts, trusted absolute executable/config paths and authorization.
/// This is the existing local review IPC, not an Internet-facing API.
pub struct BlackChpokRoleProcess{
    child:Child,
    requests:Option<SyncSender<Vec<u8>>>,
    responses:Option<Receiver<io::Result<Option<Vec<u8>>>>>,
    worker:Option<JoinHandle<io::Result<()>>>,
    errors:Option<JoinHandle<io::Result<Vec<u8>>>>,
    history:bool,
    ready:bool,
    count:usize,
}
impl BlackChpokRoleProcess{
    pub fn blackchpok_spawn(exe:&Path,mode:&str,config:&Path,hash:&str,archive:&Path,anchor:&Path,
        extra:&[OsString])->io::Result<Self>{
        use io::ErrorKind as E;
        if ![exe,config,archive,anchor].iter().all(|p|p.is_absolute())||
            hash.len()!=96||!hash.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
            return Err(E::InvalidInput.into());
        }
        let chain=OsStr::new(if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"});
        let light=OsStr::new(if cfg!(windows){"blackchpok_light_node.exe"}else{"blackchpok_light_node"});
        let name=exe.file_name().ok_or(E::InvalidInput)?;
        let valid=match mode{
            "session"=>name==chain||name==light,
            "segmented-session"=>name==chain,
            "history-session"|"history-retained-session"|"history-recovery-session"|"history-resume-session"=>name==light,
            _=>false,
        };
        if !valid||extra.len()>12{return Err(E::InvalidInput.into());}
        let canonical=exe.canonicalize()?;
        if canonical.file_name()!=Some(name)||!canonical.is_file(){return Err(E::PermissionDenied.into());}
        let history=mode!="session";
        let mut child=Command::new(canonical).args(["review",mode]).arg(config).arg(hash)
            .arg(archive).arg(anchor).args(extra).stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(Stdio::piped()).spawn()?;
        let mut input=child.stdin.take().expect("owned stdin");
        let mut output=child.stdout.take().expect("owned stdout");
        let stderr=child.stderr.take().expect("owned stderr");
        let (requests,receive)=mpsc::sync_channel::<Vec<u8>>(1);
        let (reply,responses)=mpsc::sync_channel(1);
        let mut process=Self{child,requests:Some(requests),responses:Some(responses),
            worker:None,errors:None,history,ready:false,count:0};
        process.worker=Some(thread::Builder::new().name("blackchpok_role_ipc".into()).spawn(move||{
            let initial=blackchpok_read_session_frame(&mut output,history);
            let terminal=!matches!(&initial,Ok(Some(_)));
            if reply.send(initial).is_err()||terminal{return Ok(());}
            while let Ok(request)=receive.recv(){
                let result=blackchpok_write_session_frame(&mut input,&request,history)
                    .and_then(|_|blackchpok_read_session_frame(&mut output,history));
                let terminal=!matches!(&result,Ok(Some(_)));
                if reply.send(result).is_err()||terminal{return Ok(());}
            }
            drop(input);
            // A normal close may not leave unsolicited responses.
            if blackchpok_read_session_frame(&mut output,history)?.is_some(){
                return Err(E::InvalidData.into());
            }
            Ok(())
        })?);
        process.errors=Some(thread::Builder::new().name("blackchpok_role_diagnostics".into()).spawn(move||{
            let mut bytes=Vec::new();
            stderr.take(BLACKCHPOK_ROLE_DIAGNOSTIC_MAX+1).read_to_end(&mut bytes)?;
            if bytes.len() as u64>BLACKCHPOK_ROLE_DIAGNOSTIC_MAX{return Err(E::InvalidData.into());}
            Ok(bytes)
        })?);
        Ok(process)
    }

    fn blackchpok_receive(&mut self)->io::Result<Option<Vec<u8>>>{
        let result=match self.responses.as_ref().ok_or(io::ErrorKind::NotConnected)?
            .recv_timeout(BLACKCHPOK_ROLE_RESPONSE_TIMEOUT){
            Ok(result)=>result,
            Err(mpsc::RecvTimeoutError::Timeout)=>Err(io::ErrorKind::TimedOut.into()),
            Err(mpsc::RecvTimeoutError::Disconnected)=>Err(io::ErrorKind::BrokenPipe.into()),
        };
        if !matches!(&result,Ok(Some(_))){self.requests.take();}
        result
    }
    pub fn blackchpok_initial(&mut self)->io::Result<Option<Vec<u8>>>{
        if self.ready||self.requests.is_none(){return Err(io::ErrorKind::InvalidInput.into());}
        let result=self.blackchpok_receive()?;
        self.ready=result.is_some();
        Ok(result)
    }
    /// The exact initial head/retention receipt comes from the supervisor,
    /// not the child. A mismatch permanently fences this handle.
    pub fn blackchpok_expect_initial(&mut self,expected:&[u8])->io::Result<()>{
        if self.blackchpok_initial()?.as_deref()!=Some(expected){
            self.requests.take();return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    pub fn blackchpok_remaining(&self)->usize{
        if self.ready&&self.requests.is_some(){BLACKCHPOK_ROLE_COMMAND_LIMIT-self.count}else{0}
    }
    /// Local trusted operation only. The native role still authorizes the
    /// command, revision, exact identity and payload. No automatic retry.
    pub fn blackchpok_request(&mut self,command:u8,identity:BlackChpokPhaseBlockIdentity,payload:&[u8])
        ->io::Result<Option<Vec<u8>>>{
        use io::ErrorKind as E;
        if self.blackchpok_remaining()==0{return Err(E::NotConnected.into());}
        let max=if self.history{BLACKCHPOK_ROLE_HISTORY_FRAME_MAX}else{BLACKCHPOK_ROLE_FRAME_MAX};
        let length=1+BLACKCHPOK_ROLE_RECEIPT_BYTES;
        if payload.len()>max-length{return Err(E::InvalidInput.into());}
        let mut bytes=Vec::with_capacity(length+payload.len());
        bytes.push(command);
        bytes.extend_from_slice(&blackchpok_role_receipt(identity));
        bytes.extend_from_slice(payload);
        if self.requests.as_ref().ok_or(E::NotConnected)?.try_send(bytes).is_err(){
            self.requests.take();return Err(E::BrokenPipe.into());
        }
        self.count+=1;
        self.blackchpok_receive()
    }
    /// Stop only this owned process. Reserve one command slot at the host
    /// before rolling over a session. The caller must retain the exact
    /// completed receipt before creating its successor.
    pub fn blackchpok_stop(&mut self,identity:BlackChpokPhaseBlockIdentity,payload:&[u8])->io::Result<()>{
        if self.blackchpok_request(BLACKCHPOK_ROLE_STOP,identity,payload)?.as_deref()!=Some(BLACKCHPOK_ROLE_STOPPED){
            self.requests.take();return Err(io::ErrorKind::InvalidData.into());
        }
        self.blackchpok_exit(0)
    }
    pub fn blackchpok_exit(&mut self,code:i32)->io::Result<()>{
        use io::ErrorKind as E;
        self.requests.take();
        let deadline=Instant::now()+BLACKCHPOK_ROLE_EXIT_TIMEOUT;
        let status=loop{
            if let Some(status)=self.child.try_wait()?{break status;}
            if Instant::now()>=deadline{return Err(E::TimedOut.into());}
            thread::sleep(Duration::from_millis(5));
        };
        // A trusted direct role has no inherited descendant pipe. Still
        // bound the normal worker join if an OS handle fails to close.
        while self.worker.as_ref().is_some_and(|w|!w.is_finished())
            ||self.errors.as_ref().is_some_and(|w|!w.is_finished()){
            if Instant::now()>=deadline{return Err(E::TimedOut.into());}
            thread::sleep(Duration::from_millis(5));
        }
        self.worker.take().ok_or(E::NotConnected)?.join().map_err(|_|E::InvalidData)??;
        let diagnostics=self.errors.take().ok_or(E::NotConnected)?.join().map_err(|_|E::InvalidData)??;
        self.responses.take();
        if status.code()!=Some(code)||if code==0{!diagnostics.is_empty()}
            else{!(2..=7).contains(&code)||diagnostics!=format!("BLACKCHPOK_REVIEW_ERROR_V1 {code}\n").as_bytes()}{
            return Err(E::InvalidData.into());
        }
        Ok(())
    }
}
impl Drop for BlackChpokRoleProcess{
    fn drop(&mut self){
        self.requests.take();
        self.responses.take();
        if !matches!(self.child.try_wait(),Ok(Some(_))){let _=self.child.kill();}
        let _=self.child.wait();
        // Never join a blocked pipe worker on error. Closing the directly
        // owned child normally releases it; a kernel stall is not bounded.
        if self.worker.as_ref().is_some_and(|w|w.is_finished()){
            if let Some(w)=self.worker.take(){let _=w.join();}
        }
        if self.errors.as_ref().is_some_and(|w|w.is_finished()){
            if let Some(w)=self.errors.take(){let _=w.join();}
        }
    }
}

#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_role_process_rejects_unscoped_launch(){
        let root=std::env::temp_dir().canonicalize().unwrap();
        let name=if cfg!(windows){"blackchpok_chain.exe"}else{"blackchpok_chain"};
        let exe=root.join(name);
        let hash="11".repeat(48);
        assert!(BlackChpokRoleProcess::blackchpok_spawn(&exe,"history-retained-session",&root,&hash,&root,&root,&[]).is_err());
        assert!(BlackChpokRoleProcess::blackchpok_spawn(&exe,"live",&root,&hash,&root,&root,&[]).is_err());
        assert!(BlackChpokRoleProcess::blackchpok_spawn(&root.join("other"),"session",&root,&hash,&root,&root,&[]).is_err());
        assert!(BlackChpokRoleProcess::blackchpok_spawn(&exe,"session",Path::new("relative"),&hash,&root,&root,&[]).is_err());
    }
}
