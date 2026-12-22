//! Owner-authorized aggregate-only collaboration channel.
//! No source, raw logs, API credentials or arbitrary identifiers enter the transport.
use eframe::egui;
use std::{path::PathBuf,process::{Command,Stdio},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},thread,time::{Duration,Instant}};
pub const URL:&str="https://github.com/mortalmad92/BLACK-CH-POK-IDE/issues/62";
const ROUTE:&str="repos/mortalmad92/BLACK-CH-POK-IDE/issues/62";
const INTERVAL:Duration=Duration::from_secs(300);
const DEADLINE:Duration=Duration::from_secs(20);

#[derive(Default)]
pub struct Progress{
    pub inventory:Option<usize>,pub processed:usize,pub drafts:usize,
    pub chunks:u64,pub metadata:Option<usize>,pub accepted:Option<usize>,
    pub local_replies:u64,pub local_errors:u64,pub failures:u64,
    pub cloud_models:usize,pub cloud_requests:u64,pub cloud_errors:u64,
    pub cloud_saves:usize,pub local_running:bool,pub cloud_running:bool,
    pub local_rate:Option<f64>,pub round:Option<u64>,
}
impl Progress{
    fn body(&self)->String{
        let number=|v:Option<usize>|v.map(|n|n.to_string()).unwrap_or_else(||"unknown".into());
        let rate=self.local_rate.filter(|v|v.is_finite()&&*v>=0.).map(|v|format!("{v:.2}")).unwrap_or_else(||"unknown".into());
        format!("<!-- blackchpok-public-progress-v1 -->\nOwner-enabled aggregate snapshot. Not acceptance evidence. Counts refer to the reporting session and may include recovered evidence. Lane snapshots are not atomic.\n\n| Metric | Observed |\n|---|---:|\n| Local worker running | {} |\n| Cloud worker running | {} |\n| Inventory | {} |\n| Processed slots | {} |\n| Verified draft slots | {} |\n| Chunk save/recovery events | {} |\n| Metadata compiled | {} |\n| Accepted | {} |\n| Local replies | {} |\n| Local errors | {} |\n| Pipeline failures | {} |\n| Last measured local tok/s | {} |\n| Round | {:?} |\n| Catalog models | {} |\n| Cloud requests | {} |\n| Cloud errors | {} |\n| Observed saved cloud tasks (including restored) | {} |\n\nNo credentials, source text, file names, machine paths, endpoint identifiers or raw logs are published.\n",self.local_running,self.cloud_running,number(self.inventory),self.processed,self.drafts,self.chunks,number(self.metadata),number(self.accepted),self.local_replies,self.local_errors,self.failures,rate,self.round,self.cloud_models,self.cloud_requests,self.cloud_errors,self.cloud_saves)
    }
}
fn gh_path()->Option<PathBuf>{
    #[cfg(windows)]
    let candidates=["ProgramFiles","ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os).map(|p|PathBuf::from(p).join("GitHub CLI").join("gh.exe")).collect::<Vec<_>>();
    #[cfg(not(windows))]
    let candidates=vec![PathBuf::from("/usr/bin/gh"),PathBuf::from("/usr/local/bin/gh"),PathBuf::from("/opt/homebrew/bin/gh")];
    candidates.into_iter().find(|p|p.is_absolute()&&p.is_file())
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum Status{#[default] Disabled,Waiting,Sending,Published,Unavailable,Failed}
fn send(progress:Progress,cancel:&AtomicBool)->Status{
    if cancel.load(Ordering::Acquire){return Status::Disabled;}
    let Some(exe)=gh_path()else{return Status::Unavailable;};
    let mut cmd=Command::new(exe);
    cmd.args(["api","--hostname","github.com","--method","PATCH",ROUTE,"--raw-field"])
        .arg(format!("body={}",progress.body()))
        .env("GH_PROMPT_DISABLED","1").env("GH_NO_UPDATE_NOTIFIER","1")
        .env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN")
        .env_remove("GH_ENTERPRISE_TOKEN").env_remove("GITHUB_ENTERPRISE_TOKEN")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let Ok(mut child)=cmd.spawn()else{return Status::Unavailable;};
    let start=Instant::now();
    loop{
        match child.try_wait(){
            Ok(Some(exit))=>return if exit.success(){Status::Published}else{Status::Failed},
            Ok(None)=>(),
            Err(_)=>{let _=child.kill();let _=child.wait();return Status::Failed;}
        }
        if cancel.load(Ordering::Acquire)||start.elapsed()>=DEADLINE{
            let _=child.kill();let _=child.wait();
            return if cancel.load(Ordering::Acquire){Status::Disabled}else{Status::Failed};
        }
        thread::sleep(Duration::from_millis(100));
    }
}
#[derive(Default)]
pub struct Publisher{
    enabled:bool,next:Option<Instant>,pending:Option<mpsc::Receiver<Status>>,
    cancel:Option<Arc<AtomicBool>>,status:Status,
}
impl Publisher{
    pub fn enabled(&self)->bool{self.enabled}
    pub fn status(&self)->Status{self.status}
    pub fn set_enabled(&mut self,enabled:bool){
        if self.enabled==enabled{return;}
        self.enabled=enabled;
        if !enabled{
            if let Some(c)=&self.cancel{c.store(true,Ordering::Release);}
            self.status=Status::Disabled;
        }else{
            self.status=Status::Waiting;
        }
    }
    pub fn poll(&mut self,ctx:&egui::Context){
        if let Some(rx)=&self.pending{
            let result=match rx.try_recv(){
                Ok(status)=>Some(status),
                Err(mpsc::TryRecvError::Disconnected)=>Some(Status::Failed),
                Err(mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(status)=result{
                self.pending=None;self.cancel=None;
                self.status=if self.enabled{status}else{Status::Disabled};
            }else{ctx.request_repaint_after(Duration::from_millis(200));}
        }
        if self.enabled{
            if let Some(next)=self.next{let delay=next.saturating_duration_since(Instant::now());if !delay.is_zero(){ctx.request_repaint_after(delay);}}
        }
    }
    pub fn ready(&self)->bool{self.enabled&&self.pending.is_none()&&self.next.is_none_or(|t|Instant::now()>=t)}
    pub fn submit(&mut self,progress:Progress,ctx:&egui::Context){
        if !self.ready(){return;}
        self.next=Some(Instant::now()+INTERVAL);
        let (tx,rx)=mpsc::channel();let cancel=Arc::new(AtomicBool::new(false));
        let halt=cancel.clone();let gui=ctx.clone();
        match thread::Builder::new().name("github-public-progress".into()).spawn(move||{
            let status=send(progress,&halt);let _=tx.send(status);gui.request_repaint();
        }){
            Ok(_)=>{self.pending=Some(rx);self.cancel=Some(cancel);self.status=Status::Sending;},
            Err(_)=>self.status=Status::Failed,
        }
    }
}
impl Drop for Publisher{fn drop(&mut self){if let Some(c)=&self.cancel{c.store(true,Ordering::Release);}}}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn aggregate_snapshot_never_invents_acceptance_or_rate(){
        let p=Progress{inventory:Some(367),processed:28,drafts:27,local_rate:Some(f64::NAN),..Default::default()};
        let body=p.body();
        assert!(body.contains("| Inventory | 367 |"));
        assert!(body.contains("| Accepted | unknown |"));
        assert!(body.contains("| Last measured local tok/s | unknown |"));
        assert!(!body.contains("NaN"));
    }
    #[test]
    fn publisher_requires_explicit_consent_and_respects_cadence(){
        let mut p=Publisher::default();assert!(!p.ready());
        p.set_enabled(true);assert!(p.ready());
        p.next=Some(Instant::now()+INTERVAL);assert!(!p.ready());
        p.set_enabled(false);p.set_enabled(true);assert!(!p.ready());
        p.next=Some(Instant::now());assert!(p.ready());
        let cancel=AtomicBool::new(true);
        assert_eq!(send(Progress::default(),&cancel),Status::Disabled);
        assert_eq!(ROUTE,"repos/mortalmad92/BLACK-CH-POK-IDE/issues/62");
    }
}
