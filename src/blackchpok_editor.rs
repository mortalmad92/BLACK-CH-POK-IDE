//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-EDITOR-PREVIEW; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: connect historical exact edits and Guardian observations to the existing IDE editor.
//! INVARIANT: user-selected root, one worker, exact preimage, no writes or automatic agent grants.
//! HANDOFF: docs/blackchpok_handoff.md
#![forbid(unsafe_code)]
use crate::{blackchpok_language::BlackChpokLanguage,blackchpok_verification::{
    BlackChpokWorkspaceTools,BlackChpokRequest,BlackChpokObservation,BlackChpokEdit,BlackChpokToolCode}};
use eframe::egui;
use std::{path::PathBuf,sync::{Arc,mpsc::{self,Receiver}}};

const BLACKCHPOK_EDITOR_MAX_BYTES:usize=64*1024;
struct BlackChpokEditorSnapshot {
    tools:BlackChpokWorkspaceTools,
    path:String,
    before:String,
}
impl BlackChpokEditorSnapshot {
    fn blackchpok_read(root:PathBuf,path:String)->Result<Self,BlackChpokToolCode>{
        let tools=BlackChpokWorkspaceTools::blackchpok_new(&root)?;
        let BlackChpokObservation::File{bytes}=tools.blackchpok_execute(BlackChpokRequest::ReadFile{path:&path})?
            else{return Err(BlackChpokToolCode::InvalidArguments);};
        let before=blackchpok_editor_text(bytes)?;
        Ok(Self{tools,path,before})
    }
    fn blackchpok_preview(&self,old:&str,new:&str)->Result<String,BlackChpokToolCode>{
        let BlackChpokObservation::Preview{proposed}=self.tools.blackchpok_execute(
            BlackChpokRequest::PreviewEdit{path:&self.path,expected:self.before.as_bytes(),
                edit:BlackChpokEdit::Exact{old,new,replace_all:false}})?
            else{return Err(BlackChpokToolCode::InvalidArguments);};
        blackchpok_editor_text(proposed)
    }
}
fn blackchpok_editor_text(bytes:Vec<u8>)->Result<String,BlackChpokToolCode>{
    if bytes.len()>BLACKCHPOK_EDITOR_MAX_BYTES{return Err(BlackChpokToolCode::LimitExceeded);}
    if bytes.contains(&0){return Err(BlackChpokToolCode::InvalidArguments);}
    String::from_utf8(bytes).map_err(|_|BlackChpokToolCode::InvalidArguments)
}

// Reused from STABLE rust/native_menu/src/blackchpok_workspace.rs.
// Exact changed range, not a minimal edit script or approval receipt.
fn blackchpok_changed_range<'a>(old: &'a str, new: &'a str) -> (usize, Vec<&'a str>, Vec<&'a str>) {
    let a: Vec<_> = old.split_inclusive('\n').collect();
    let b: Vec<_> = new.split_inclusive('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x,y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev())
        .take_while(|(x,y)| x == y).count();
    (prefix+1, a[prefix..a.len()-suffix].to_vec(), b[prefix..b.len()-suffix].to_vec())
}
struct BlackChpokEditorDelta{
    line:usize,removed:usize,added:usize,before:String,after:String,
}
impl BlackChpokEditorDelta{
    fn blackchpok_new(old:&str,new:&str)->Self{
        let (line,removed,added)=blackchpok_changed_range(old,new);
        // Render control characters and line endings explicitly. Keep the
        // original full before/after views unchanged for context.
        Self{line,removed:removed.len(),added:added.len(),
            before:format!("{:?}",removed.concat()),after:format!("{:?}",added.concat())}
    }
}
struct BlackChpokEditorResult{
    snapshot:Arc<BlackChpokEditorSnapshot>,
    proposed:Option<String>,
    delta:Option<BlackChpokEditorDelta>,
}
#[derive(Default)]
pub(crate) struct BlackChpokEditor{
    root:String,path:String,old:String,new:String,
    worker:Option<Receiver<Result<BlackChpokEditorResult,BlackChpokToolCode>>>,
    view:Option<BlackChpokEditorResult>,
    error:Option<BlackChpokToolCode>,
}
impl BlackChpokEditor {
    fn blackchpok_start(&mut self,ctx:&egui::Context,
        work:impl FnOnce()->Result<BlackChpokEditorResult,BlackChpokToolCode>+Send+'static){
        if self.worker.is_some(){return;}
        self.view=None;self.error=None;
        let (send,receive)=mpsc::sync_channel(1);
        let ctx=ctx.clone();
        match std::thread::Builder::new().name("blackchpok_editor_preview".into()).spawn(move||{
            let _=send.send(work());ctx.request_repaint();
        }){
            Ok(_)=>self.worker=Some(receive),
            Err(_)=>self.error=Some(BlackChpokToolCode::Unavailable),
        }
    }
    fn blackchpok_poll(&mut self){
        let Some(worker)=&self.worker else{return;};
        match worker.try_recv(){
            Ok(result)=>{
                self.worker=None;
                match result{Ok(view)=>self.view=Some(view),Err(error)=>self.error=Some(error)}
            }
            Err(mpsc::TryRecvError::Empty)=>{}
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.worker=None;self.error=Some(BlackChpokToolCode::Unavailable);
            }
        }
    }
    pub(crate) fn blackchpok_show(&mut self,ui:&mut egui::Ui,language:&BlackChpokLanguage){
        self.blackchpok_poll();
        let tr=|key:&str|language.blackchpok_text(key);
        ui.separator();
        ui.heading(tr("blackchpok_editor_preview_title"));
        ui.label(tr("blackchpok_editor_readonly_notice"));
        let busy=self.worker.is_some();
        let root_changed=ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.root)
            .hint_text(tr("blackchpok_editor_root")).char_limit(4096).desired_width(f32::INFINITY)).changed();
        let path_changed=ui.add_enabled(!busy,egui::TextEdit::singleline(&mut self.path)
            .hint_text(tr("blackchpok_editor_path")).char_limit(4096).desired_width(f32::INFINITY)).changed();
        if root_changed||path_changed{self.view=None;self.error=None;self.old.clear();self.new.clear();}
        let root=PathBuf::from(&self.root);
        if ui.add_enabled(!busy&&root.is_absolute()&&!self.path.is_empty(),egui::Button::new(tr("blackchpok_editor_read"))).clicked(){
            let path=self.path.clone();self.old.clear();self.new.clear();
            self.blackchpok_start(ui.ctx(),move||Ok(BlackChpokEditorResult{
                snapshot:Arc::new(BlackChpokEditorSnapshot::blackchpok_read(root,path)?),proposed:None,delta:None}));
        }
        if busy{ui.label(tr("blackchpok_editor_busy"));}
        if let Some(error)=self.error{
            ui.label(tr(match error{
                BlackChpokToolCode::PermissionDenied=>"blackchpok_editor_denied",
                BlackChpokToolCode::StaleRevision=>"blackchpok_editor_stale",
                BlackChpokToolCode::LimitExceeded=>"blackchpok_editor_limit",
                BlackChpokToolCode::InvalidArguments=>"blackchpok_editor_invalid",
                _=>"blackchpok_editor_unavailable",
            }));
        }
        if self.view.is_some(){
            ui.label(tr("blackchpok_editor_old"));
            let changed_old=ui.add_enabled(!busy,egui::TextEdit::multiline(&mut self.old).char_limit(8192)
                .desired_rows(3).desired_width(f32::INFINITY)).changed();
            ui.label(tr("blackchpok_editor_new"));
            let changed_new=ui.add_enabled(!busy,egui::TextEdit::multiline(&mut self.new).char_limit(8192)
                .desired_rows(3).desired_width(f32::INFINITY)).changed();
            if changed_old||changed_new{if let Some(view)=&mut self.view{view.proposed=None;view.delta=None;}}
            if ui.add_enabled(!busy&&!self.old.is_empty(),egui::Button::new(tr("blackchpok_editor_preview"))).clicked(){
                if let Some(view)=&self.view{
                    let snapshot=Arc::clone(&view.snapshot);let old=self.old.clone();let new=self.new.clone();
                    self.blackchpok_start(ui.ctx(),move||{
                        let proposed=snapshot.blackchpok_preview(&old,&new)?;
                        let delta=BlackChpokEditorDelta::blackchpok_new(&snapshot.before,&proposed);
                        Ok(BlackChpokEditorResult{snapshot,proposed:Some(proposed),delta:Some(delta)})
                    });
                }
            }
        }
        if let Some(view)=&self.view{
            if let Some(delta)=&view.delta{
                ui.label(format!("{} {} · -{} / +{}",tr("blackchpok_editor_changed_range"),delta.line,delta.removed,delta.added));
                ui.weak(tr("blackchpok_editor_range_notice"));
                ui.collapsing(tr("blackchpok_editor_exact_delta"),|ui|{
                    egui::ScrollArea::both().id_salt("blackchpok_editor_delta").max_height(160.).show(ui,|ui|{
                        ui.label(tr("blackchpok_editor_before"));
                        ui.add(egui::Label::new(egui::RichText::new(&delta.before).monospace()).selectable(true));
                        ui.label(tr("blackchpok_editor_after"));
                        ui.add(egui::Label::new(egui::RichText::new(&delta.after).monospace()).selectable(true));
                    });
                });
            }
            ui.label(format!("{} — {} B",tr("blackchpok_editor_before"),view.snapshot.before.len()));
            egui::ScrollArea::both().id_salt("blackchpok_editor_before").max_height(240.).show(ui,|ui|{
                let mut text=view.snapshot.before.as_str();
                ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
            });
            if let Some(proposed)=&view.proposed{
                ui.label(format!("{} — {} B",tr("blackchpok_editor_after"),proposed.len()));
                egui::ScrollArea::both().id_salt("blackchpok_editor_after").max_height(240.).show(ui,|ui|{
                    let mut text=proposed.as_str();
                    ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                });
            }
        }
        if ui.add_enabled(!busy&&(self.view.is_some()||self.error.is_some()),egui::Button::new(tr("blackchpok_editor_clear"))).clicked(){
            self.view=None;self.error=None;self.old.clear();self.new.clear();
        }
    }
}
#[cfg(test)]
mod blackchpok_tests{
    use super::*;
    #[test]
    fn blackchpok_changed_range_handles_insert_delete_and_final_newline() {
        assert_eq!(blackchpok_changed_range("a\nb\nc\n", "a\nx\nc\n"), (2, vec!["b\n"], vec!["x\n"]));
        assert_eq!(blackchpok_changed_range("a\n", "a\nb"), (2, vec![], vec!["b"]));
        assert_eq!(blackchpok_changed_range("a\n", "a"), (1, vec!["a\n"], vec!["a"]));
        assert_eq!(blackchpok_changed_range("a\nb", "a\n"), (2, vec!["b"], vec![]));
        assert_eq!(blackchpok_changed_range("same", "same"), (2, vec![], vec![]));
    }
    #[test]
    fn blackchpok_editor_delta_preserves_crlf_and_control_bytes(){
        let d=BlackChpokEditorDelta::blackchpok_new("one\r\ntwo\r\n","one\r\nthree\t\r\n");
        assert_eq!((d.line,d.removed,d.added),(2,1,1));
        assert_eq!(d.before,format!("{:?}","two\r\n"));
        assert_eq!(d.after,format!("{:?}","three\t\r\n"));
    }
    #[test]
    fn blackchpok_editor_bounded_utf8(){
        assert_eq!(blackchpok_editor_text("рядок\r\n".as_bytes().to_vec()).unwrap(),"рядок\r\n");
        assert_eq!(blackchpok_editor_text(vec![b'x';BLACKCHPOK_EDITOR_MAX_BYTES+1]),Err(BlackChpokToolCode::LimitExceeded));
        assert_eq!(blackchpok_editor_text(vec![0]),Err(BlackChpokToolCode::InvalidArguments));
        assert_eq!(blackchpok_editor_text(vec![255]),Err(BlackChpokToolCode::InvalidArguments));
    }
    #[test]
    fn blackchpok_editor_uses_guardian_without_writing(){
        let root=std::env::temp_dir().canonicalize().unwrap().join(format!("blackchpok_editor_{}_{}",
            std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct BlackChpokTemp(PathBuf);
        impl Drop for BlackChpokTemp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let tmp=BlackChpokTemp(root);
        let path=tmp.0.join("source.rs");
        let bytes=b"one\r\ntwo\r\n";
        std::fs::write(&path,bytes).unwrap();
        let snapshot=BlackChpokEditorSnapshot::blackchpok_read(tmp.0.clone(),"source.rs".into()).unwrap();
        assert_eq!(snapshot.blackchpok_preview("two","three").unwrap(),"one\r\nthree\r\n");
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
        assert!(snapshot.blackchpok_preview("absent","three").is_err());
        std::fs::write(&path,b"changed").unwrap();
        assert_eq!(snapshot.blackchpok_preview("two","three"),Err(BlackChpokToolCode::StaleRevision));
    }
}
