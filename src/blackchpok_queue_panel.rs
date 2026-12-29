//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-QUEUE-PANEL; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: Explicit local queue management in the existing IDE; no automatic dispatch.
//! HANDOFF: docs/blackchpok_handoff.md
//! Provenance: STABLE 40d155931fb66121775cc0b65c0cdcb255c8cdd8, rust/blackchpok_queue.rs.
#![forbid(unsafe_code)]
use crate::{blackchpok_autonomous_policy::BlackChpokTaskStatus,
    blackchpok_language::BlackChpokLanguage,
    blackchpok_queue::{BlackChpokNativeQueue,BlackChpokNewTask},
    blackchpok_verification::BlackChpokWorkspaceTools};
use eframe::egui;
use std::{fs,io,path::{Path,PathBuf},sync::mpsc::{self,Receiver}};

const BLACKCHPOK_PROFILE_DIR:&str="blackchpok_queue_profile";
fn blackchpok_open_profile(parent:&Path)->io::Result<BlackChpokNativeQueue>{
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
    BlackChpokNativeQueue::blackchpok_open(&root)
}
fn blackchpok_enqueue_goal(queue:&mut BlackChpokNativeQueue,root:&Path,chat:String,goal:String)->io::Result<()>{
    let tools=BlackChpokWorkspaceTools::blackchpok_new(root).map_err(|_|io::ErrorKind::PermissionDenied)?;
    let workspace=tools.blackchpok_workspace();
    let profile=queue.blackchpok_evidence_root();
    if workspace.starts_with(profile)||profile.starts_with(workspace){return Err(io::ErrorKind::PermissionDenied.into());}
    let workspace=workspace.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    // A local monotonic identifier under the exclusive queue writer.
    // This is not a cryptographic authorization token.
    let mut number=queue.blackchpok_tasks().len().checked_add(1).ok_or(io::ErrorKind::InvalidInput)?;
    let id=loop{
        let id=format!("blackchpok_task_{number}");
        if !queue.blackchpok_tasks().iter().any(|t|t.spec.id==id){break id;}
        number=number.checked_add(1).ok_or(io::ErrorKind::InvalidInput)?;
    };
    queue.blackchpok_enqueue(BlackChpokNewTask{id,chat_id:chat,workspace,goal,from_user:true,dependencies:vec![]})
}
type BlackChpokQueueReply=(Option<BlackChpokNativeQueue>,io::Result<()>);
#[derive(Default)]
pub(crate) struct BlackChpokQueuePanel{
    parent:String,workspace:String,chat:String,goal:String,
    queue:Option<BlackChpokNativeQueue>,
    worker:Option<Receiver<BlackChpokQueueReply>>,
    error:bool,
}
impl BlackChpokQueuePanel{
    fn blackchpok_launch(&mut self,ctx:&egui::Context,work:impl FnOnce()->BlackChpokQueueReply+Send+'static){
        let (tx,rx)=mpsc::sync_channel(1);let ctx=ctx.clone();
        self.error=false;
        match std::thread::Builder::new().name("blackchpok_queue_io".into()).spawn(move||{
            let _=tx.send(work());ctx.request_repaint();
        }){
            Ok(_)=>self.worker=Some(rx),
            Err(_)=>self.error=true,
        }
    }
    fn blackchpok_poll(&mut self){
        let Some(worker)=&self.worker else{return;};
        match worker.try_recv(){
            Ok((queue,result))=>{self.queue=queue;self.error=result.is_err();self.worker=None;}
            Err(mpsc::TryRecvError::Disconnected)=>{self.worker=None;self.error=true;}
            Err(mpsc::TryRecvError::Empty)=>(),
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        self.blackchpok_poll();
        let tr=|key:&str|language.blackchpok_text(key);
        let busy=self.worker.is_some();
        ui.label(tr("blackchpok_queue_notice"));
        if self.error{ui.label(tr("blackchpok_queue_error"));}
        if busy{ui.label(tr("blackchpok_queue_busy"));return;}
        if self.queue.is_none(){
            ui.add(egui::TextEdit::singleline(&mut self.parent).char_limit(4096)
                .hint_text(tr("blackchpok_queue_parent")).desired_width(f32::INFINITY));
            if ui.add_enabled(Path::new(&self.parent).is_absolute(),egui::Button::new(tr("blackchpok_queue_open"))).clicked(){
                let parent=PathBuf::from(&self.parent);
                self.blackchpok_launch(ui.ctx(),move||match blackchpok_open_profile(&parent){
                    Ok(queue)=>(Some(queue),Ok(())),Err(e)=>(None,Err(e)),
                });
            }
            return;
        }
        let queue=self.queue.as_ref().unwrap();
        let paused=queue.blackchpok_paused();
        let recovery=queue.blackchpok_tasks().iter().any(|task|task.recovery_required);
        let fault=queue.blackchpok_storage_fault();
        ui.horizontal_wrapped(|ui|{
            ui.label(format!("{}: {}",tr("blackchpok_queue_total"),queue.blackchpok_tasks().len()));
            if paused{ui.label(tr("blackchpok_queue_paused"));}
            if recovery||fault{ui.label(tr("blackchpok_queue_fenced"));}
        });
        let mut pause=false;let mut close=false;
        ui.horizontal_wrapped(|ui|{
            pause=ui.add_enabled(!fault&&!recovery,egui::Button::new(tr(if paused{"blackchpok_queue_resume"}else{"blackchpok_queue_pause"}))).clicked();
            close=ui.button(tr("blackchpok_queue_close")).clicked();
        });
        if close{self.queue=None;self.goal.clear();self.workspace.clear();self.chat.clear();return;}
        if pause{
            let mut queue=self.queue.take().unwrap();
            self.blackchpok_launch(ui.ctx(),move||{let result=queue.blackchpok_set_paused(!paused);(Some(queue),result)});
            return;
        }
        ui.add(egui::TextEdit::singleline(&mut self.workspace).char_limit(4096).hint_text(tr("blackchpok_queue_workspace")).desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::singleline(&mut self.chat).char_limit(64).hint_text(tr("blackchpok_queue_chat")).desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::multiline(&mut self.goal).char_limit(8192).desired_rows(2).hint_text(tr("blackchpok_queue_goal")).desired_width(f32::INFINITY));
        if ui.add_enabled(!fault&&!recovery&&Path::new(&self.workspace).is_absolute()&&!self.chat.trim().is_empty()&&!self.goal.trim().is_empty(),
            egui::Button::new(tr("blackchpok_queue_add"))).clicked(){
            let mut queue=self.queue.take().unwrap();
            let root=PathBuf::from(&self.workspace);let chat=self.chat.trim().to_owned();let goal=self.goal.clone();
            self.blackchpok_launch(ui.ctx(),move||{let result=blackchpok_enqueue_goal(&mut queue,&root,chat,goal);(Some(queue),result)});
            return;
        }
        let queue=self.queue.as_ref().unwrap();
        for task in queue.blackchpok_tasks().iter().rev().take(100){
            let status=tr(match task.status{
                BlackChpokTaskStatus::Pending=>"blackchpok_queue_pending",BlackChpokTaskStatus::Active=>"blackchpok_queue_active",
                BlackChpokTaskStatus::Done=>"blackchpok_queue_done",BlackChpokTaskStatus::Failed=>"blackchpok_queue_failed",
                BlackChpokTaskStatus::Paused=>"blackchpok_queue_paused",BlackChpokTaskStatus::Cancelled=>"blackchpok_queue_cancelled",
            });
            ui.label(format!("{} · {} · {}",task.spec.id,status,task.spec.chat_id));
            let goal:String=task.spec.goal.chars().take(256).collect();
            ui.label(goal);
            if task.status==BlackChpokTaskStatus::Done&&!task.recovery_required&&!fault&&!task.result.is_empty(){
                // The only displayed completion is the locally persisted
                // host-accepted result. Model text stays inert/plain text.
                ui.push_id(&task.spec.id,|ui|{
                    ui.collapsing(tr("blackchpok_queue_result"),|ui|{
                        ui.add(egui::Label::new(task.result.as_str()).selectable(true));
                    });
                });
            }
            if task.recovery_required{ui.label(tr("blackchpok_queue_fenced"));}
            ui.separator();
        }
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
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
        assert_eq!(agent.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::ResultReview));
        assert_eq!(agent.blackchpok_tasks()[0].status,BlackChpokTaskStatus::Active);
        agent.blackchpok_review_result(true).unwrap();
        drop(agent);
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
        assert_eq!(agent.blackchpok_step(&mut model,100,&stop),Ok(BlackChpokAgentStep::Stopped));
        assert!(stop.load(std::sync::atomic::Ordering::Acquire));
        assert!(agent.blackchpok_events().is_empty());
        assert!(agent.blackchpok_result_review().is_none());
        assert_eq!(agent.blackchpok_tasks()[1].status,BlackChpokTaskStatus::Paused);
        assert!(agent.blackchpok_tasks()[1].recovery_required);
        drop(agent);
        let queue=blackchpok_open_profile(&parent).unwrap();
        assert_eq!(queue.blackchpok_tasks()[0].result,"inspection complete");
        assert!(queue.blackchpok_tasks()[1].recovery_required);
        assert!(queue.blackchpok_tasks()[1].result.is_empty());
        assert_eq!(fs::read(workspace.join("sample.rs")).unwrap(),b"pub fn sample() {}");
    }
}
